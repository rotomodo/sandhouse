//! `/isalive`: how every part of the system is doing, as the copy of the
//! app that answers sees it. 🟢 working, 🟡 slow, behind or not set up,
//! 🔴 down. JSON, or a small page for a browser (`?format=json` for JSON
//! there too); 503 when anything is 🔴, for uptime monitors.
//!
//! What the app reaches itself: postgres, the change notices' listener
//! (the direct connection), the background jobs (whoever holds their lock:
//! the worker, in production), the embedding queue, the PDF and LaTeX
//! services, R2, SMTP and the search model. Containers it doesn't otherwise
//! talk to (the other copy of the app, nginx, redis) come from
//! `ISALIVE_CHECKS`: `name=url` pairs, comma separated, each `http(s)://`
//! (any 2xx answer), `redis://host[:port]` (answers PING) or
//! `tcp://host:port` (takes a connection).
//!
//! Every check runs at once, each cut off after `TIMEOUT`. One report
//! serves everyone for `FRESH`, so the endpoint can't be used to hammer
//! what it checks.

use std::{
    env,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use futures_util::future::join_all;
use openidconnect::reqwest;
use serde::Deserialize;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::Mutex,
};

use sqlx::PgPool;

use crate::{db, files::R2, jobs, mail::Mailer, state::AppState};
use models::health::{Check, Level, Report};

/// How long one check may take before it counts as down.
const TIMEOUT: Duration = Duration::from_secs(5);
/// A check that works but takes longer than this is 🟡.
const SLOW: Duration = Duration::from_secs(2);
/// How long a report is served before checking again.
const FRESH: Duration = Duration::from_secs(15);
/// The embedding queue is behind when something due has waited this long.
const EMBED_BEHIND_SECS: f64 = 15.0 * 60.0;

pub fn router() -> Router<AppState> {
    Router::new().route("/isalive", get(isalive))
}

#[derive(Deserialize)]
struct Params {
    format: Option<String>,
}

async fn isalive(State(state): State<AppState>, Query(params): Query<Params>, headers: HeaderMap) -> Response {
    let report = report(&state).await;
    let status = if report.level == Level::Red { StatusCode::SERVICE_UNAVAILABLE } else { StatusCode::OK };
    let no_store = [(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))];
    let wants_html = headers
        .get(header::ACCEPT)
        .and_then(|accept| accept.to_str().ok())
        .is_some_and(|accept| accept.contains("text/html"));
    if wants_html && params.format.as_deref() != Some("json") {
        (status, no_store, Html(page(&report))).into_response()
    } else {
        (status, no_store, Json(report.as_ref().clone())).into_response()
    }
}

/// The last report if it's fresh, else a new one. Requests that come in
/// while it's being made wait for it.
async fn report(state: &AppState) -> Arc<Report> {
    /// The last report, and when it was made.
    static LAST: Mutex<Option<(Instant, Arc<Report>)>> = Mutex::const_new(None);
    let mut last = LAST.lock().await;
    if let Some((at, report)) = last.as_ref()
        && at.elapsed() < FRESH
    {
        return report.clone();
    }
    let report = Arc::new(check_all(state).await);
    *last = Some((Instant::now(), report.clone()));
    report
}

async fn check_all(state: &AppState) -> Report {
    let (database, live, jobs, embedding, pdf, latex, voice, files, email, search, extra) = tokio::join!(
        timed("Database", database(&state.db)),
        timed("Live updates", live_updates(state.bus.listening())),
        timed("Background jobs", background_jobs(&state.db)),
        timed("Embedding queue", embedding_queue(&state.db)),
        timed("PDF service", service(state.pdf.health_url(), "PDF_URL", "exporting to PDF")),
        timed("LaTeX service", service(state.latex.health_url(), "LATEX_URL", "compiling LaTeX")),
        timed("Voice (LiveKit)", service(state.voice.health_url(), "LIVEKIT_API_KEY", "voice")),
        timed("File storage", file_storage(state.files.r2())),
        timed("Email", email(state.mailer.as_deref())),
        timed("Search model", search_model(state.embedder.is_some())),
        join_all(extra_checks().into_iter().map(|(name, target)| timed(name, target.check()))),
    );
    let checks = [database, live, jobs, embedding, pdf, latex, voice, files, email, search].into_iter().chain(extra);
    Report::new(
        env::var("HOSTNAME").ok().filter(|name| !name.is_empty()),
        env!("CARGO_PKG_VERSION").to_owned(),
        chrono::Utc::now(),
        checks.collect(),
    )
}

type Outcome = (Level, String);

/// Runs `check`, cut off after `TIMEOUT`, and notes how long it took; a
/// 🟢 that took over `SLOW` is 🟡.
async fn timed(name: impl Into<String>, check: impl Future<Output = Outcome>) -> Check {
    let start = Instant::now();
    let (level, detail) = match tokio::time::timeout(TIMEOUT, check).await {
        Ok(outcome) => outcome,
        Err(_) => (Level::Red, format!("no answer within {} s", TIMEOUT.as_secs())),
    };
    let took = start.elapsed();
    let (level, detail) = if level == Level::Green && took > SLOW {
        (Level::Yellow, format!("{detail} (slow: {:.1} s)", took.as_secs_f64()))
    } else {
        (level, detail)
    };
    Check::new(name, level, detail, took.as_millis() as u64)
}

async fn database(db: &PgPool) -> Outcome {
    let pgvector = sqlx::query_scalar::<_, String>("SELECT extversion FROM pg_extension WHERE extname = 'vector'")
        .fetch_optional(db)
        .await;
    match pgvector {
        Ok(Some(version)) => (Level::Green, format!("connected, pgvector {version}")),
        Ok(None) => (Level::Yellow, "connected, but pgvector isn't installed".into()),
        Err(err) => (Level::Red, err.to_string()),
    }
}

async fn live_updates(listening: bool) -> Outcome {
    if listening {
        (Level::Green, "listening for change notices".into())
    } else {
        (Level::Red, "not listening for change notices: chat and other live updates won't arrive".into())
    }
}

async fn background_jobs(db: &PgPool) -> Outcome {
    match jobs::running(db).await {
        Ok(true) => (Level::Green, "a process holds the jobs' lock and runs them".into()),
        Ok(false) => (Level::Red, "nothing runs the background jobs: is the worker up?".into()),
        Err(err) => (Level::Red, err.to_string()),
    }
}

async fn embedding_queue(db: &PgPool) -> Outcome {
    match db::embed_jobs::backlog(db).await {
        Ok(backlog) => {
            let oldest = backlog.oldest_secs.unwrap_or(0.0);
            let mut detail = format!("{} waiting", backlog.due);
            if backlog.due > 0 {
                detail += &format!(", the oldest for {}", ago(oldest));
            }
            if backlog.failed > 0 {
                detail += &format!(", {} given up on", backlog.failed);
            }
            let level = if oldest > EMBED_BEHIND_SECS { Level::Yellow } else { Level::Green };
            (level, detail)
        }
        Err(err) => (Level::Red, err.to_string()),
    }
}

/// A service with a `/health` (`health_url`), set by `var`, for `what`.
async fn service(health_url: Option<String>, var: &str, what: &str) -> Outcome {
    match health_url {
        Some(url) => http_ok(&url).await,
        None => (Level::Yellow, format!("{var} isn't set, so {what} is off")),
    }
}

async fn file_storage(r2: Option<&R2>) -> Outcome {
    match r2 {
        Some(r2) => match r2.reachable().await {
            Ok(()) => (Level::Green, "R2 answers".into()),
            Err(err) => (Level::Red, format!("{err:#}")),
        },
        None => (Level::Yellow, "R2 isn't set up, so uploads are kept in Postgres".into()),
    }
}

async fn email(mailer: Option<&Mailer>) -> Outcome {
    match mailer {
        Some(mailer) => match mailer.check().await {
            Ok(()) => (Level::Green, "the SMTP server answers".into()),
            Err(err) => (Level::Red, err),
        },
        None => (Level::Yellow, "SMTP isn't set up, so emails are only logged".into()),
    }
}

async fn search_model(loaded: bool) -> Outcome {
    if loaded {
        (Level::Green, "loaded".into())
    } else {
        (Level::Yellow, "not loaded, so search is by keywords only".into())
    }
}

/// Something `ISALIVE_CHECKS` names.
#[derive(Debug, PartialEq)]
enum Target {
    Http(String),
    Redis(String),
    Tcp(String),
    /// An entry that doesn't parse, and why.
    Bad(String),
}

impl Target {
    async fn check(self) -> Outcome {
        match self {
            Target::Http(url) => http_ok(&url).await,
            Target::Redis(address) => redis_ping(&address).await,
            Target::Tcp(address) => match TcpStream::connect(&address).await {
                Ok(_) => (Level::Green, "takes connections".into()),
                Err(err) => (Level::Red, err.to_string()),
            },
            Target::Bad(why) => (Level::Red, why),
        }
    }
}

fn extra_checks() -> Vec<(String, Target)> {
    parse_checks(&env::var("ISALIVE_CHECKS").unwrap_or_default())
}

/// `name=url, name=url`. A Redis address's password, if any, is dropped:
/// PING answers NOAUTH without it, which is enough to tell it's up.
fn parse_checks(list: &str) -> Vec<(String, Target)> {
    list.split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            let Some((name, url)) = entry.split_once('=') else {
                return (entry.to_owned(), Target::Bad("ISALIVE_CHECKS wants name=url here".into()));
            };
            let url = url.trim();
            let host =
                |rest: &str| rest.rsplit_once('@').map_or(rest, |(_, host)| host).trim_end_matches('/').to_owned();
            let target = if url.starts_with("http://") || url.starts_with("https://") {
                Target::Http(url.to_owned())
            } else if let Some(rest) = url.strip_prefix("redis://") {
                let host = host(rest);
                Target::Redis(if host.contains(':') { host } else { format!("{host}:6379") })
            } else if let Some(rest) = url.strip_prefix("tcp://") {
                Target::Tcp(host(rest))
            } else {
                Target::Bad("not http(s)://, redis:// or tcp://".into())
            };
            (name.trim().to_owned(), target)
        })
        .collect()
}

/// A GET that answers 2xx.
async fn http_ok(url: &str) -> Outcome {
    static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(TIMEOUT)
            .build()
            .unwrap_or_default()
    });
    match HTTP.get(url).send().await {
        Ok(response) if response.status().is_success() => (Level::Green, format!("answers {}", response.status())),
        Ok(response) => (Level::Red, format!("answered {}", response.status())),
        Err(err) => (Level::Red, error_chain(&err)),
    }
}

/// Redis answers PING: PONG, or NOAUTH when it wants a password.
async fn redis_ping(address: &str) -> Outcome {
    let answer = async {
        let mut stream = TcpStream::connect(address).await?;
        stream.write_all(b"PING\r\n").await?;
        let mut answer = [0u8; 64];
        let read = stream.read(&mut answer).await?;
        std::io::Result::Ok(String::from_utf8_lossy(&answer[..read]).trim().to_owned())
    };
    match answer.await {
        Ok(answer) if answer.starts_with("+PONG") => (Level::Green, "PONG".into()),
        Ok(answer) if answer.starts_with("-NOAUTH") => (Level::Green, "up (wants a password for more)".into()),
        Ok(answer) => (Level::Red, format!("answered {answer:?}")),
        Err(err) => (Level::Red, err.to_string()),
    }
}

/// An error and what caused it: reqwest's own message is only "error
/// sending request".
fn error_chain(err: &dyn std::error::Error) -> String {
    let mut text = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        text += &format!(": {cause}");
        source = cause.source();
    }
    text
}

/// `secs` as people say it: 40 s, 12 min, 3 h.
fn ago(secs: f64) -> String {
    match secs {
        s if s < 90.0 => format!("{s:.0} s"),
        s if s < 90.0 * 60.0 => format!("{:.0} min", s / 60.0),
        s => format!("{:.0} h", s / 3600.0),
    }
}

/// The report as a page: a table of the checks, refreshed every 30 s.
fn page(report: &Report) -> String {
    let headline = match report.level {
        Level::Green => "Everything's working",
        Level::Yellow => "Working, but something's slow or off",
        Level::Red => "Something's down",
    };
    let rows: String = report
        .checks
        .iter()
        .map(|check| {
            format!(
                "<tr class=\"{level}\"><td>{emoji}</td><th>{name}</th><td>{detail}</td><td class=\"ms\">{ms} ms</td></tr>",
                level = match check.level {
                    Level::Green => "green",
                    Level::Yellow => "yellow",
                    Level::Red => "red",
                },
                emoji = check.status,
                name = escape(&check.name),
                detail = escape(&check.detail),
                ms = check.ms,
            )
        })
        .collect();
    let instance = report.instance.as_deref().map(|name| format!(" · {}", escape(name))).unwrap_or_default();
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="refresh" content="30">
<meta name="robots" content="noindex">
<title>{emoji} SandHouse status</title>
<style>
  :root {{ color-scheme: light dark; font-family: system-ui, sans-serif; }}
  body {{ max-width: 52rem; margin: 2rem auto; padding: 0 1rem; }}
  h1 {{ font-size: 1.4rem; }}
  .meta {{ color: GrayText; font-size: .9rem; }}
  table {{ border-collapse: collapse; width: 100%; margin-top: 1rem; }}
  td, th {{ padding: .5rem .6rem; border-bottom: 1px solid color-mix(in srgb, currentColor 15%, transparent); text-align: left; vertical-align: top; }}
  th {{ white-space: nowrap; }}
  .ms {{ color: GrayText; white-space: nowrap; text-align: right; font-variant-numeric: tabular-nums; }}
  tr.red td:nth-child(3) {{ color: #d33; }}
</style>
</head>
<body>
<h1>{emoji} {headline}</h1>
<p class="meta">Checked {at} UTC by version {version}{instance} · refreshes every 30 s · <a href="?format=json">JSON</a></p>
<table>{rows}</table>
</body>
</html>
"#,
        emoji = report.status,
        at = report.checked_at.format("%Y-%m-%d %H:%M:%S"),
        version = escape(&report.version),
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list_of_extra_checks() {
        let checks = parse_checks(
            " sandhouse-b = http://sandhouse-b:8080/api/health, redis=redis://:secret@redis, \
             cache=redis://cache:6380/, db=tcp://db:5432, oops, ftp=ftp://x,",
        );
        assert_eq!(
            checks,
            [
                ("sandhouse-b".to_owned(), Target::Http("http://sandhouse-b:8080/api/health".into())),
                ("redis".to_owned(), Target::Redis("redis:6379".into())),
                ("cache".to_owned(), Target::Redis("cache:6380".into())),
                ("db".to_owned(), Target::Tcp("db:5432".into())),
                ("oops".to_owned(), Target::Bad("ISALIVE_CHECKS wants name=url here".into())),
                ("ftp".to_owned(), Target::Bad("not http(s)://, redis:// or tcp://".into())),
            ]
        );
        assert!(parse_checks("").is_empty());
    }

    #[test]
    fn the_page_escapes_what_it_shows() {
        let check = Check::new("<b>", Level::Red, "a & b", 3);
        let report = Report::new(Some("x".into()), "1".into(), chrono::Utc::now(), vec![check]);
        let page = page(&report);
        assert!(page.contains("&lt;b&gt;") && page.contains("a &amp; b") && !page.contains("<b>"));
    }

    #[test]
    fn waits_read_as_people_say_them() {
        assert_eq!(ago(40.0), "40 s");
        assert_eq!(ago(12.0 * 60.0), "12 min");
        assert_eq!(ago(3.0 * 3600.0), "3 h");
    }
}
