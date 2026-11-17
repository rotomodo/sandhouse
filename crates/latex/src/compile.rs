//! One compile: the project's files into a fresh folder, Tectonic run on
//! them in the sandbox (`sandbox`), and the PDF, log and diagnostics back.
//!
//! Each job gets `<LATEX_WORK>/job-…/` with `src/` (the files, read only to
//! Tectonic) and `out/` (where it writes the PDF, log and SyncTeX; the only
//! place it may write). Tectonic keeps its other files (`.aux`, `.toc`,
//! `.bbl`) in memory, and runs BibTeX and the reruns cross-references need
//! by itself. The folder is deleted when the job ends.
//!
//! Tectonic runs `--untrusted` (no shell escape, whatever the document
//! asks), with the offline bundle and no `PATH`.

use std::{
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
    time::{Duration, Instant},
};

use anyhow::{Context, anyhow, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use models::latex::{CompileRequest, CompileResult, CompileStatus, Diagnostic, FileContents, ProjectFile, Severity};
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::{
    log,
    project::Project,
    sandbox::{Limits, Spec},
};

/// Of the log and of Tectonic's output, at most this much goes back.
const MAX_TEXT: usize = 1024 * 1024;
/// Exit status of the sandbox helper when it couldn't set up.
const SANDBOX_FAILED: i32 = 125;

/// How the service runs compiles; from the environment (`main`).
#[derive(Clone, Debug)]
pub struct Config {
    /// Tectonic's binary.
    pub tectonic: PathBuf,
    /// The unpacked TeX bundle: a folder of files with a `SHA256SUM`.
    pub bundle: PathBuf,
    /// Tectonic's cache: the LaTeX format it makes on the first compile.
    pub cache: PathBuf,
    /// Where jobs' folders go.
    pub work: PathBuf,
    /// Wall-clock time a compile may take.
    pub timeout: Duration,
    pub limits: Limits,
    /// Anything else Tectonic must read on this system.
    pub extra_read: Vec<PathBuf>,
    /// This binary, which runs the sandbox helper.
    pub helper: PathBuf,
}

/// Compiles a request. `Err` only for faults of the service itself; a
/// document that doesn't compile is an `Ok` with its errors.
pub async fn compile(config: &Config, request: &CompileRequest) -> anyhow::Result<CompileResult> {
    let started = Instant::now();
    let project = match Project::from_request(request) {
        Ok(project) => project,
        Err(why) => {
            return Ok(CompileResult {
                status: CompileStatus::Invalid,
                pdf: None,
                synctex: None,
                diagnostics: vec![error(why)],
                log: String::new(),
                output: String::new(),
                took_ms: 0,
            });
        }
    };
    let options = Options { synctex: request.synctex, stop_on_first_error: request.stop_on_first_error };
    let mut result = run(config, &project, options, false).await?;
    result.took_ms = started.elapsed().as_millis().try_into().unwrap_or(u64::MAX);
    Ok(result)
}

/// Compiles a small document with the cache writable, so Tectonic makes its
/// LaTeX format now rather than in someone's first compile (where the cache
/// is read only). Fails if Tectonic, the bundle or the sandbox don't work.
pub async fn warm_up(config: &Config) -> anyhow::Result<()> {
    let request = CompileRequest {
        main: "main.tex".into(),
        files: vec![ProjectFile {
            path: "main.tex".into(),
            contents: FileContents::Text(
                "\\documentclass{article}\n\\begin{document}\nHello, $x^2$.\n\\end{document}\n".into(),
            ),
        }],
        ..Default::default()
    };
    let project = Project::from_request(&request).map_err(|why| anyhow!(why))?;
    let options = Options { synctex: false, stop_on_first_error: true };
    let result = run(config, &project, options, true).await?;
    if result.status != CompileStatus::Success {
        bail!("the warm-up document didn't compile: {:?}\n{}", result.diagnostics, result.output);
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Options {
    synctex: bool,
    stop_on_first_error: bool,
}

async fn run(
    config: &Config,
    project: &Project,
    options: Options,
    cache_writable: bool,
) -> anyhow::Result<CompileResult> {
    let job = tempfile::Builder::new().prefix("job-").tempdir_in(&config.work).context("making the job's folder")?;
    let result = run_in(config, project, options, cache_writable, job.path()).await;
    // Deleting it (up to `LATEX_FILE_MB` of output) blocks: not on a
    // runtime thread.
    match tokio::task::spawn_blocking(move || job.close()).await {
        Ok(Ok(())) => {}
        Ok(Err(err)) => tracing::warn!(%err, "couldn't delete a job's folder"),
        Err(err) => tracing::warn!(%err, "deleting a job's folder panicked"),
    }
    result
}

/// The compile itself, in `job`'s folder.
async fn run_in(
    config: &Config,
    project: &Project,
    options: Options,
    cache_writable: bool,
    job: &Path,
) -> anyhow::Result<CompileResult> {
    let src = job.join("src");
    let out = job.join("out");
    tokio::fs::create_dir(&src).await?;
    tokio::fs::create_dir(&out).await?;
    project.write(&src).await.context("writing the document's files")?;

    let mut args: Vec<std::ffi::OsString> = vec!["-X".into(), "compile".into(), "--untrusted".into()];
    args.extend(["--bundle".into(), config.bundle.clone().into_os_string()]);
    args.extend(["--outdir".into(), out.clone().into_os_string()]);
    args.push("--keep-logs".into());
    if options.synctex {
        args.push("--synctex".into());
    }
    if !options.stop_on_first_error {
        args.extend(["-Z".into(), "continue-on-errors".into()]);
    }
    args.push(project.main.clone().into());

    let mut read = vec![config.bundle.clone(), src.clone()];
    let mut write = vec![out.clone()];
    if cache_writable {
        write.push(config.cache.clone());
    } else {
        read.push(config.cache.clone());
    }
    read.extend(config.extra_read.iter().cloned());
    read.extend(existing(&["/dev/urandom", "/dev/random"]));
    write.extend(existing(&["/dev/null"]));
    let spec = Spec {
        read,
        write,
        exec: vec![config.tectonic.clone()],
        limits: config.limits,
        program: config.tectonic.clone(),
        args,
        parent: Some(std::process::id()),
    };

    let ran = sandboxed(config, &spec, &src, &out).await?;

    let stem = project.stem();
    // `paper.v2.tex` makes `paper.v2.pdf`: add to the stem, don't replace
    // its last "extension".
    let read_out = |ext: &str| tokio::fs::read(out.join(format!("{}.{ext}", stem.display())));
    let pdf = read_out("pdf").await.ok().filter(|pdf| pdf.starts_with(b"%PDF"));
    let synctex = if options.synctex { read_out("synctex.gz").await.ok() } else { None };
    let log_text = read_out("log").await.map(|log| String::from_utf8_lossy(&log).into_owned()).unwrap_or_default();

    let paths = project.paths();
    let root = src.to_string_lossy();
    let mut diagnostics = log::parse(&log_text, &log::Files { paths: &paths, root: &root });
    let has_errors = |diagnostics: &[Diagnostic]| diagnostics.iter().any(|d| d.severity == Severity::Error);

    let status = if ran.timed_out || ran.status.signal().is_some() {
        diagnostics.push(error(if ran.timed_out {
            format!("The compile took longer than {} seconds and was stopped.", config.timeout.as_secs())
        } else {
            "The compile used too much time or memory and was stopped.".into()
        }));
        CompileStatus::TooBig
    } else if ran.status.success() && pdf.is_some() && !has_errors(&diagnostics) {
        CompileStatus::Success
    } else {
        if !has_errors(&diagnostics) {
            // Nothing in the log: Tectonic's own messages say what.
            diagnostics.extend(output_errors(&ran.stderr));
        }
        if !has_errors(&diagnostics) {
            diagnostics.push(error("The document didn't compile.".into()));
        }
        CompileStatus::Failed
    };

    Ok(CompileResult {
        status,
        pdf: pdf.map(|pdf| STANDARD.encode(pdf)),
        synctex: synctex.map(|data| STANDARD.encode(data)),
        diagnostics,
        log: cut(log_text),
        output: cut(format!("{}{}", ran.stdout, ran.stderr)),
        took_ms: 0,
    })
}

struct Ran {
    status: ExitStatus,
    timed_out: bool,
    stdout: String,
    stderr: String,
}

/// Runs `spec` through the sandbox helper, in `cwd`, for at most the
/// timeout.
async fn sandboxed(config: &Config, spec: &Spec, cwd: &Path, home: &Path) -> anyhow::Result<Ran> {
    let mut child = tokio::process::Command::new(&config.helper)
        .arg("sandbox")
        .args(spec.to_args())
        .current_dir(cwd)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/nonexistent")
        .env("LANG", "C.UTF-8")
        .env("TECTONIC_CACHE_DIR", &config.cache)
        .env("TECTONIC_UNTRUSTED_MODE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .context("starting the sandbox")?;
    let stdout = tokio::spawn(read_capped(child.stdout.take().expect("piped")));
    let stderr = tokio::spawn(read_capped(child.stderr.take().expect("piped")));

    let (status, timed_out) = match tokio::time::timeout(config.timeout, child.wait()).await {
        Ok(status) => (status?, false),
        Err(_) => {
            kill_group(&mut child);
            (child.wait().await?, true)
        }
    };
    let stdout = stdout.await?;
    let stderr = stderr.await?;
    if status.code() == Some(SANDBOX_FAILED) && stderr.starts_with("ant-latex sandbox:") {
        bail!("{}", stderr.trim());
    }
    Ok(Ran { status, timed_out, stdout, stderr })
}

fn kill_group(child: &mut tokio::process::Child) {
    if let Some(pid) = child.id().and_then(|pid| i32::try_from(pid).ok()) {
        #[cfg(target_os = "linux")]
        {
            // SAFETY: kill touches no memory. `child.id()` is only `Some`
            // until tokio reaps the child, so it hasn't been reaped and
            // its pid can't have been reused; with `process_group(0)` that
            // pid is also its group's, so this signals only the helper and
            // what it started.
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = pid;
    }
    let _ = child.start_kill();
}

/// Reads all of `reader`, keeping the first `MAX_TEXT` bytes, so a document
/// printing in a loop can't fill the service's memory.
async fn read_capped(mut reader: impl AsyncRead + Unpin) -> String {
    let mut kept = Vec::new();
    let mut buf = [0; 16 * 1024];
    while let Ok(n) = reader.read(&mut buf).await {
        if n == 0 {
            break;
        }
        let room = MAX_TEXT.saturating_sub(kept.len());
        kept.extend_from_slice(&buf[..n.min(room)]);
    }
    String::from_utf8_lossy(&kept).into_owned()
}

/// Tectonic's `error: main.tex:3: Undefined control sequence` lines.
fn output_errors(output: &str) -> Vec<Diagnostic> {
    output
        .lines()
        .filter_map(|line| line.strip_prefix("error: "))
        .map(|message| {
            let mut parts = message.splitn(3, ':');
            match (parts.next(), parts.next().and_then(|n| n.trim().parse().ok()), parts.next()) {
                (Some(file), Some(line), Some(rest)) if !file.contains(' ') => Diagnostic {
                    severity: Severity::Error,
                    file: Some(file.trim_start_matches("./").to_owned()),
                    line: Some(line),
                    message: rest.trim().to_owned(),
                    details: String::new(),
                },
                _ => error(message.trim().to_owned()),
            }
        })
        .collect()
}

fn error(message: String) -> Diagnostic {
    Diagnostic { severity: Severity::Error, file: None, line: None, message, details: String::new() }
}

/// At most `MAX_TEXT` bytes, on a character boundary.
fn cut(mut text: String) -> String {
    if text.len() > MAX_TEXT {
        let mut end = MAX_TEXT;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("\n[… cut short]");
    }
    text
}

fn existing(paths: &[&str]) -> Vec<PathBuf> {
    paths.iter().map(PathBuf::from).filter(|path| path.exists()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tectonic_error_lines() {
        let found = output_errors(
            "note: Running TeX ...\nerror: chapters/intro.tex:3: Undefined control sequence\nerror: halted on potentially-recoverable error as specified\n",
        );
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].file.as_deref(), Some("chapters/intro.tex"));
        assert_eq!(found[0].line, Some(3));
        assert_eq!(found[0].message, "Undefined control sequence");
        assert_eq!(found[1].file, None);
    }

    #[test]
    fn cuts_long_text_on_a_character() {
        let text = "é".repeat(MAX_TEXT);
        let cut = cut(text);
        assert!(cut.len() <= MAX_TEXT + 20);
        assert!(cut.ends_with("[… cut short]"));
    }
}
