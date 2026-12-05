//! OAuth 2.1 for MCP clients, so an assistant like Claude can connect by
//! the server's address alone: it's told where to sign in, sends the user
//! here to say yes, and gets short-lived tokens it renews itself. Those
//! tokens are checked by `/mcp` exactly like personal ones (`backend::mcp`,
//! `db::api_tokens::authenticate`). See docs/guides/mcp.md.
//!
//! The flow, as the MCP spec has it:
//!
//! 1. `/mcp` answers a client without a token `401` with a
//!    `resource_metadata` link (in `backend::mcp`).
//! 2. That document (`/.well-known/oauth-protected-resource`, RFC 9728)
//!    names us as the authorization server, whose own metadata
//!    (`/.well-known/oauth-authorization-server`, RFC 8414) lists the rest.
//! 3. The client registers itself (`POST /oauth/register`, RFC 7591): a
//!    name and where codes may go. Anyone can, so a name proves nothing.
//! 4. It sends the user's browser to `GET /oauth/authorize` with PKCE.
//!    Signed out, they sign in first and come back (`RETURN_COOKIE`).
//!    Then the consent page (`/oauth/consent/<id>`, `ui::pages::oauth`)
//!    shows the app, where it redirects, and lets them pick read or write
//!    and which boards; its form posts to `POST /api/oauth/consent`, which
//!    redirects back to the app with a code.
//! 5. The client trades the code for an access token (an hour) and a
//!    refresh token (`POST /oauth/token`), and later the refresh token for
//!    a new pair. Each refresh token works once; one used twice revokes
//!    everything (likewise codes).
//!
//! Clients are public (no secret: they run on people's computers, or say
//! they do), so PKCE with S256 is required and redirect URIs must match
//! what was registered, except for the port of a loopback one (RFC 8252).
//! Not yet: Client ID Metadata Documents, where the client_id is a URL we'd
//! fetch; clients fall back to registering when we don't advertise them.

use std::{borrow::Cow, collections::HashMap, fmt::Display};

use axum::{
    Form, Router,
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use axum_extra::extract::{CookieJar, cookie::Cookie};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower_http::cors::{Any, CorsLayer};
use uuid::Uuid;

use crate::{
    auth::session::{self, CurrentUser, MaybeUser, hash_token, new_token},
    db::{
        self,
        oauth::{ACCESS_TOKEN_SECONDS, NewRequest, NewTokens, Redeemed, Refreshed},
    },
    state::AppState,
};
use models::{
    oauth::{SCOPE_READ, SCOPE_WRITE, scope_for},
    token::{NewToken, TokenAccess},
    web::html_escape,
};

/// What an OAuth access token looks like: `sh_oat_` and 43 URL-safe
/// characters, like a personal one (`sh_pat_`) but an hour long.
const ACCESS_PREFIX: &str = "sh_oat_";
/// And a refresh token.
const REFRESH_PREFIX: &str = "sh_ort_";
/// Client ids we hand out.
const CLIENT_PREFIX: &str = "sh_client_";

/// Holds the `/oauth/authorize` URL someone arrived at signed out, or the
/// invite they were opening (`routes::invites`), so signing in (any way)
/// brings them back to it. See `take_return`.
pub const RETURN_COOKIE: &str = "ant_oauth_return";

/// How many clients may register an hour, all together. Registering is
/// open to anyone, so this keeps a flood from filling the table; the ones
/// never approved go after a day (`db::oauth::prune`).
const REGISTRATIONS_PER_HOUR: i64 = 300;

pub fn router() -> Router<AppState> {
    // Called by clients from anywhere, some of them in a browser (the MCP
    // Inspector). No cookies are read here, so any origin may.
    let cors = CorsLayer::new().allow_origin(Any).allow_methods([Method::GET, Method::POST]).allow_headers([
        header::CONTENT_TYPE,
        header::AUTHORIZATION,
        "mcp-protocol-version".parse().expect("header name"),
    ]);
    let open = Router::new()
        .route("/.well-known/oauth-protected-resource", get(resource_metadata))
        .route("/.well-known/oauth-protected-resource/mcp", get(resource_metadata))
        .route("/.well-known/oauth-authorization-server", get(server_metadata))
        .route("/.well-known/openai-apps-challenge", get(openai_challenge))
        .route("/oauth/register", post(register))
        .route("/oauth/token", post(token))
        .route("/oauth/revoke", post(revoke))
        .layer(cors);
    Router::new().merge(open).route("/oauth/authorize", get(authorize)).route("/api/oauth/consent", post(consent))
}

/// The MCP endpoint's URL: what tokens are for (the "resource").
pub fn resource(state: &AppState) -> String {
    state.url("/mcp")
}

/// Where `/mcp`'s 401 points clients.
pub fn resource_metadata_url(state: &AppState) -> String {
    state.url("/.well-known/oauth-protected-resource/mcp")
}

async fn resource_metadata(State(state): State<AppState>) -> Response {
    json_ok(json!({
        "resource": resource(&state),
        "authorization_servers": [state.public_url.as_str()],
        "scopes_supported": [SCOPE_READ, SCOPE_WRITE],
        "bearer_methods_supported": ["header"],
        "resource_name": "SandHouse",
    }))
}

async fn server_metadata(State(state): State<AppState>) -> Response {
    // The issuer: the site's address, PUBLIC_URL without a trailing slash.
    let base = state.public_url.as_str();
    json_ok(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/oauth/authorize"),
        "token_endpoint": format!("{base}/oauth/token"),
        "registration_endpoint": format!("{base}/oauth/register"),
        "revocation_endpoint": format!("{base}/oauth/revoke"),
        "response_types_supported": ["code"],
        "response_modes_supported": ["query"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "revocation_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": [SCOPE_READ, SCOPE_WRITE],
        "authorization_response_iss_parameter_supported": true,
    }))
}

/// Proves to OpenAI that we own the domain, when submitting the plugin to
/// ChatGPT's directory: it gives a token, and checks we serve it here. Set
/// OPENAI_APPS_CHALLENGE to it; without it this is a 404.
async fn openai_challenge() -> Response {
    match std::env::var("OPENAI_APPS_CHALLENGE") {
        Ok(token) if !token.trim().is_empty() => {
            ([(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"))], token.trim().to_owned())
                .into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

// ---------------------------------------------------------------------------
// Registration (RFC 7591)

#[derive(Deserialize)]
struct Registration {
    #[serde(default)]
    redirect_uris: Vec<String>,
    client_name: Option<String>,
    grant_types: Option<Vec<String>>,
    response_types: Option<Vec<String>>,
}

async fn register(State(state): State<AppState>, body: Bytes) -> Result<Response, OAuthError> {
    let Ok(input) = serde_json::from_slice::<Registration>(&body) else {
        return Err(OAuthError::bad("invalid_client_metadata", "expected a JSON object with redirect_uris"));
    };
    if input.redirect_uris.is_empty() || input.redirect_uris.len() > 10 {
        return Err(OAuthError::bad("invalid_redirect_uri", "give between 1 and 10 redirect_uris"));
    }
    for uri in &input.redirect_uris {
        check_redirect_uri(uri).map_err(|why| OAuthError::bad("invalid_redirect_uri", format!("{uri}: {why}")))?;
    }
    let grants_ok =
        input.grant_types.iter().flatten().all(|grant| grant == "authorization_code" || grant == "refresh_token");
    let responses_ok = input.response_types.iter().flatten().all(|kind| kind == "code");
    if !grants_ok || !responses_ok {
        return Err(OAuthError::bad(
            "invalid_client_metadata",
            "only the authorization_code and refresh_token grants, and the code response type, are supported",
        ));
    }
    let allowed = db::rate_limits::allow(&state.db, "oauth_register", "", REGISTRATIONS_PER_HOUR)
        .await
        .or_server("checking the OAuth registration limit")?;
    if !allowed {
        return Err(OAuthError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "temporarily_unavailable",
            "too many new apps this hour; try again later",
        ));
    }

    let name = clean_name(input.client_name.as_deref().unwrap_or_default());
    let (random, _) = new_token();
    let client_id = format!("{CLIENT_PREFIX}{random}");
    db::oauth::register_client(&state.db, &client_id, &name, &input.redirect_uris)
        .await
        .or_server("registering an OAuth client")?;
    tracing::info!(%client_id, client_name = %name, "registered an OAuth client");
    // Whatever way it asked to authenticate, it's a public client: say so,
    // and it sends no secret.
    Ok(no_store(
        StatusCode::CREATED,
        json!({
            "client_id": client_id,
            "client_id_issued_at": chrono::Utc::now().timestamp(),
            "client_name": name,
            "redirect_uris": input.redirect_uris,
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
        }),
    ))
}

/// An app's name as people will see it: no control characters, at most
/// 100 characters, and something even when it gave nothing.
fn clean_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(100).collect();
    if name.is_empty() { "An unnamed app".into() } else { name }
}

/// Schemes a code must never be sent to.
const REFUSED_SCHEMES: [&str; 10] =
    ["javascript", "data", "file", "vbscript", "about", "blob", "ftp", "ws", "wss", "mailto"];

/// Whether `uri` can be a redirect URI: https anywhere, http only back to
/// this computer (RFC 8252's loopback), or an app's own scheme
/// (`cursor://…`). Never a fragment.
fn check_redirect_uri(uri: &str) -> Result<(), &'static str> {
    if uri.len() > 2000 {
        return Err("too long");
    }
    let url = url::Url::parse(uri).map_err(|_| "not a URL")?;
    if url.fragment().is_some() {
        return Err("redirect URIs can't have a fragment");
    }
    match url.scheme() {
        "https" if url.host_str().is_some_and(|host| !host.is_empty()) => Ok(()),
        "https" => Err("needs a host"),
        "http" if is_loopback(&url) => Ok(()),
        "http" => Err("plain http is only allowed for localhost or 127.0.0.1"),
        scheme if REFUSED_SCHEMES.contains(&scheme) => Err("that scheme isn't allowed"),
        _ => Ok(()),
    }
}

fn is_loopback(url: &url::Url) -> bool {
    matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

/// Whether `given` is the registered redirect URI `registered`: exactly, or
/// for a loopback one, on any port (apps on the user's computer pick a free
/// port each time).
fn redirect_matches(registered: &str, given: &str) -> bool {
    if registered == given {
        return true;
    }
    let (Ok(registered), Ok(given)) = (url::Url::parse(registered), url::Url::parse(given)) else {
        return false;
    };
    registered.scheme() == "http"
        && given.scheme() == "http"
        && is_loopback(&registered)
        && registered.host_str() == given.host_str()
        && registered.path() == given.path()
        && registered.query() == given.query()
}

// ---------------------------------------------------------------------------
// Authorization

#[derive(Deserialize)]
struct AuthorizeParams {
    response_type: Option<String>,
    client_id: Option<String>,
    redirect_uri: Option<String>,
    state: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
    scope: Option<String>,
    resource: Option<String>,
}

async fn authorize(
    State(state): State<AppState>,
    user: MaybeUser,
    jar: CookieJar,
    uri: Uri,
    Query(params): Query<AuthorizeParams>,
) -> Response {
    // Until the client and where it redirects are known good, problems are
    // shown here: redirecting to an unchecked URI would make us an open
    // redirect.
    let Some(client_id) = params.client_id.as_deref() else {
        return error_page("This link is missing which app is asking (client_id). Try connecting from the app again.");
    };
    let client = match db::oauth::client(&state.db, client_id).await {
        Ok(Some(client)) => client,
        Ok(None) => {
            return error_page(
                "We don't know the app that sent you here. It may have been registered a while ago and removed; try removing SandHouse from the app and connecting it again.",
            );
        }
        Err(err) => return page_broken("looking up an OAuth client", err),
    };
    let redirect_uri = match params.redirect_uri.as_deref() {
        Some(given) if client.redirect_uris.iter().any(|registered| redirect_matches(registered, given)) => {
            given.to_owned()
        }
        Some(_) => {
            return error_page(
                "The app asked to send you somewhere it didn't register. For your safety, we stopped here.",
            );
        }
        None if client.redirect_uris.len() == 1 => client.redirect_uris[0].clone(),
        None => return error_page("The app didn't say where to send you back to (redirect_uri)."),
    };

    // From here on, the app hears about problems.
    let app_state = params.state.clone().filter(|app_state| app_state.len() <= 1000);
    let back = |error: &str, description: &str| {
        let mut pairs = vec![("error", error), ("error_description", description)];
        if let Some(app_state) = app_state.as_deref() {
            pairs.push(("state", app_state));
        }
        redirect_with(&redirect_uri, &pairs, state.public_url.as_str())
    };
    if params.response_type.as_deref() != Some("code") {
        return back("unsupported_response_type", "only response_type=code is supported");
    }
    let challenge_ok = params.code_challenge.as_deref().is_some_and(|challenge| {
        challenge.len() == 43 && challenge.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    });
    if params.code_challenge_method.as_deref() != Some("S256") || !challenge_ok {
        return back("invalid_request", "PKCE is required, with code_challenge_method=S256");
    }
    if params.state.as_ref().is_some_and(|app_state| app_state.len() > 1000) {
        return back("invalid_request", "state is too long");
    }
    let canonical = resource(&state);
    if let Some(asked) = params.resource.as_deref()
        && !is_our_resource(asked, &canonical, &state)
    {
        return back("invalid_target", NOT_OUR_RESOURCE);
    }

    let Some(user) = user.0 else {
        // Sign in first, then come back here.
        let path = uri.path_and_query().map(|pq| pq.as_str().to_owned()).unwrap_or_default();
        if path.len() > 3500 {
            return error_page("This sign-in link is too long. Try connecting from the app again.");
        }
        let cookie = session::app_cookie(RETURN_COOKIE, path, "/", time::Duration::minutes(15), state.secure_cookies);
        return (jar.add(cookie), Redirect::to("/signin")).into_response();
    };

    let wants_write = params.scope.as_deref().is_none_or(|scope| scope.split_whitespace().any(|s| s == SCOPE_WRITE));
    let request = NewRequest {
        user: user.id,
        client_id: &client.id,
        redirect_uri: &redirect_uri,
        state: params.state.as_deref(),
        code_challenge: params.code_challenge.as_deref().unwrap_or_default(),
        resource: &canonical,
        wants_write,
    };
    match db::oauth::start_request(&state.db, &request).await {
        Ok(id) => Redirect::to(&format!("/oauth/consent/{id}")).into_response(),
        Err(err) => {
            tracing::error!("starting an OAuth sign-in: {err}");
            back("server_error", "something went wrong on our side")
        }
    }
}

/// Takes the `/oauth/authorize` URL or invite someone was on before
/// signing in, if any, so the sign-in routes send them back there instead
/// of home.
pub fn take_return(jar: CookieJar) -> (CookieJar, Option<String>) {
    let back = jar
        .get(RETURN_COOKIE)
        .map(|cookie| cookie.value().to_owned())
        // Only ever our own authorize page or an invite, so it can't be an
        // open redirect.
        .filter(|path| is_return(path));
    let jar = if jar.get(RETURN_COOKIE).is_some() { jar.remove(Cookie::build(RETURN_COOKIE).path("/")) } else { jar };
    (jar, back)
}

/// Whether `path` is somewhere sign-in may send people back to.
fn is_return(path: &str) -> bool {
    path.starts_with("/oauth/authorize?") || path.strip_prefix("/invite/").is_some_and(models::invite::is_code)
}

/// `uri` with these query parameters added, plus `iss` (RFC 9207), as a
/// redirect. Works for an app's own scheme too.
fn redirect_with(uri: &str, params: &[(&str, &str)], issuer: &str) -> Response {
    let Ok(mut url) = url::Url::parse(uri) else {
        return error_page("The app's address to send you back to isn't valid.");
    };
    {
        let mut query = url.query_pairs_mut();
        for (key, value) in params {
            query.append_pair(key, value);
        }
        query.append_pair("iss", issuer);
    }
    // 303: the consent form is a POST, and the app must get a GET.
    (StatusCode::SEE_OTHER, [(header::LOCATION, url.as_str())]).into_response()
}

/// What the consent page's form sends: the sign-in, the answer, and if yes,
/// read or write and which boards (`board` once per box ticked).
type ConsentForm = Vec<(String, String)>;

async fn consent(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
    Form(form): Form<ConsentForm>,
) -> Response {
    // The session cookie is SameSite=Lax, so other sites can't post this
    // signed in anyway; this says no to any that try.
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok())
        && !crate::mcp::same_origin(origin, &state.public_url)
    {
        return error_page("That form came from another site.");
    }
    let field = |name: &str| form.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
    let Some(id) = field("request").and_then(|id| id.parse::<Uuid>().ok()) else {
        return error_page("This sign-in is missing. Try connecting from the app again.");
    };
    let user = user.0;

    if field("decision") != Some("approve") {
        return match db::oauth::deny(&state.db, id, user.id).await {
            Ok(Some(answer)) => {
                let mut params = vec![("error", "access_denied"), ("error_description", "the user said no")];
                if let Some(app_state) = answer.state.as_deref() {
                    params.push(("state", app_state));
                }
                redirect_with(&answer.redirect_uri, &params, state.public_url.as_str())
            }
            Ok(None) => error_page("This sign-in has expired or was already answered. You can close this page."),
            Err(err) => page_broken("denying an OAuth sign-in", err),
        };
    }

    let access = field("access").and_then(TokenAccess::from_slug).unwrap_or(TokenAccess::Read);
    let boards = if field("boards") == Some("some") {
        let mut picked: Vec<Uuid> =
            form.iter().filter(|(key, _)| key == "board").filter_map(|(_, value)| value.parse().ok()).collect();
        picked.sort();
        picked.dedup();
        if picked.is_empty() || picked.len() > NewToken::MAX_BOARDS {
            return error_page("Pick at least one board (at most 50), or all of them. Go back and try again.");
        }
        // All of them at once: the ones of those they're on.
        match db::boards::reached(&state.db, user.id, Some(&picked)).await {
            Ok(theirs) if theirs.len() == picked.len() => {}
            Ok(_) => return error_page("You can only pick boards you're on."),
            Err(err) => return page_broken("checking boards for an OAuth grant", err),
        }
        Some(picked)
    } else {
        None
    };

    let (code, code_hash) = new_token();
    match db::oauth::approve(&state.db, id, user.id, &code_hash, access, boards.as_deref()).await {
        Ok(Some(answer)) => {
            tracing::info!(user_id = %user.id, request = %id, "approved an OAuth sign-in");
            let mut params = vec![("code", code.as_str())];
            if let Some(app_state) = answer.state.as_deref() {
                params.push(("state", app_state));
            }
            redirect_with(&answer.redirect_uri, &params, state.public_url.as_str())
        }
        Ok(None) => error_page("This sign-in has expired or was already answered. Start again from the app."),
        Err(err) => page_broken("approving an OAuth sign-in", err),
    }
}

// ---------------------------------------------------------------------------
// Tokens

async fn token(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Result<Response, OAuthError> {
    let form: HashMap<String, String> = url::form_urlencoded::parse(&body).into_owned().collect();
    let field = |name: &str| form.get(name).map(String::as_str).filter(|value| !value.is_empty());
    // Public clients say who they are in the form; one that sends HTTP Basic
    // anyway is read from there (and its secret ignored: there isn't one).
    let client_id = field("client_id").map(str::to_owned).or_else(|| basic_client_id(&headers));
    let Some(client_id) = client_id else {
        return Err(OAuthError::new(StatusCode::UNAUTHORIZED, "invalid_client", "send your client_id"));
    };

    match field("grant_type") {
        Some("authorization_code") => {
            let (Some(code), Some(verifier)) = (field("code"), field("code_verifier")) else {
                return Err(OAuthError::invalid_request("send code and code_verifier"));
            };
            let redeemed =
                db::oauth::redeem_code(&state.db, &hash_token(code)).await.or_server("redeeming an OAuth code")?;
            let code = match redeemed {
                Redeemed::Fresh(code) => code,
                Redeemed::Reused => return Err(OAuthError::invalid_grant("that code was already used")),
                Redeemed::Unknown => return Err(OAuthError::invalid_grant("that code isn't valid or has expired")),
            };
            if code.client_id != client_id {
                return Err(OAuthError::invalid_grant("that code was issued to another client"));
            }
            if field("redirect_uri").is_some_and(|uri| uri != code.redirect_uri) {
                return Err(OAuthError::invalid_grant("redirect_uri doesn't match the one the code was sent to"));
            }
            if !pkce_matches(verifier, &code.code_challenge) {
                return Err(OAuthError::invalid_grant("code_verifier doesn't match the code_challenge"));
            }
            if field("resource").is_some_and(|asked| !is_our_resource(asked, &code.resource, &state)) {
                return Err(OAuthError::bad("invalid_target", NOT_OUR_RESOURCE));
            }
            let Some(grant) = db::oauth::create_grant(&state.db, &code).await.or_server("making an OAuth grant")?
            else {
                return Err(OAuthError::invalid_grant("this account can't connect apps right now"));
            };
            tracing::info!(user_id = %code.user_id, %grant, client_id = %code.client_id, "connected an OAuth app");
            issue(&state, grant).await
        }
        Some("refresh_token") => {
            let Some(refresh) = field("refresh_token") else {
                return Err(OAuthError::invalid_request("send refresh_token"));
            };
            match db::oauth::use_refresh_token(&state.db, &hash_token(refresh), &client_id)
                .await
                .or_server("using an OAuth refresh token")?
            {
                Refreshed::Grant(grant) => issue(&state, grant).await,
                Refreshed::Reused => {
                    Err(OAuthError::invalid_grant("that refresh token was already used; connect again"))
                }
                Refreshed::Invalid => Err(OAuthError::invalid_grant("that refresh token isn't valid; connect again")),
            }
        }
        Some(_) => Err(OAuthError::bad("unsupported_grant_type", "use authorization_code or refresh_token")),
        None => Err(OAuthError::invalid_request("send grant_type")),
    }
}

/// A fresh access token and refresh token for `grant`.
async fn issue(state: &AppState, grant: Uuid) -> Result<Response, OAuthError> {
    let (random, _) = new_token();
    let access_token = format!("{ACCESS_PREFIX}{random}");
    let (random, _) = new_token();
    let refresh_token = format!("{REFRESH_PREFIX}{random}");
    let prefix: String = access_token.chars().take(ACCESS_PREFIX.len() + 6).collect();
    let tokens = NewTokens {
        access_hash: &hash_token(&access_token),
        prefix: &prefix,
        refresh_hash: &hash_token(&refresh_token),
    };
    let Some(access) = db::oauth::issue_tokens(&state.db, grant, &tokens).await.or_server("issuing OAuth tokens")?
    else {
        return Err(OAuthError::invalid_grant("this connection was removed; connect again"));
    };
    Ok(no_store(
        StatusCode::OK,
        json!({
            "access_token": access_token,
            "token_type": "Bearer",
            "expires_in": ACCESS_TOKEN_SECONDS,
            "refresh_token": refresh_token,
            "scope": scope_for(access),
        }),
    ))
}

/// Whether a client's `resource` (RFC 8707) is the one these tokens are
/// for: the MCP endpoint, or the site as a whole.
fn is_our_resource(asked: &str, resource: &str, state: &AppState) -> bool {
    let asked = asked.trim_end_matches('/');
    asked == resource || asked == state.public_url.as_str()
}

/// What a client asking for any other `resource` is told.
const NOT_OUR_RESOURCE: &str = "tokens here are only for this site's MCP server";

/// The client id from an `Authorization: Basic` header, if one was sent.
fn basic_client_id(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let encoded = value.strip_prefix("Basic ").or_else(|| value.strip_prefix("basic "))?;
    let decoded = String::from_utf8(STANDARD.decode(encoded.trim()).ok()?).ok()?;
    let id = decoded.split(':').next()?;
    let id = url::form_urlencoded::parse(format!("x={id}").as_bytes()).next()?.1.into_owned();
    (!id.is_empty()).then_some(id)
}

/// PKCE (RFC 7636, S256): the verifier the client kept hashes to the
/// challenge it sent first.
fn pkce_matches(verifier: &str, challenge: &str) -> bool {
    let well_formed = (43..=128).contains(&verifier.len())
        && verifier.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'));
    well_formed && URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())) == challenge
}

/// RFC 7009: always 200, whether the token was ours or not.
async fn revoke(State(state): State<AppState>, body: Bytes) -> Result<StatusCode, OAuthError> {
    let token = url::form_urlencoded::parse(&body).find(|(key, _)| key == "token").map(|(_, value)| value.into_owned());
    if let Some(token) = token.filter(|token| !token.is_empty()) {
        db::oauth::revoke_token(&state.db, &hash_token(&token)).await.or_server("revoking an OAuth token")?;
    }
    Ok(StatusCode::OK)
}

// ---------------------------------------------------------------------------
// Responses

fn json_ok(body: Value) -> Response {
    ([(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))], body.to_string()).into_response()
}

/// JSON nobody should cache: anything with a token or a client in it.
fn no_store(status: StatusCode, body: Value) -> Response {
    let headers = [
        (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
    ];
    (status, headers, body.to_string()).into_response()
}

/// An OAuth error answer (RFC 6749 section 5.2): `{error, error_description}`,
/// never cached. The token, registration and revocation endpoints return
/// it as their `Err`, so `?` answers with it.
struct OAuthError {
    status: StatusCode,
    error: &'static str,
    description: Cow<'static, str>,
}

impl OAuthError {
    fn new(status: StatusCode, error: &'static str, description: impl Into<Cow<'static, str>>) -> Self {
        Self { status, error, description: description.into() }
    }

    /// A 400 with this error code.
    fn bad(error: &'static str, description: impl Into<Cow<'static, str>>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, error, description)
    }

    fn invalid_request(description: &'static str) -> Self {
        Self::bad("invalid_request", description)
    }

    fn invalid_grant(description: &'static str) -> Self {
        Self::bad("invalid_grant", description)
    }

    /// Something failed on our side (already logged).
    fn server() -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "server_error", "something went wrong on our side")
    }
}

impl IntoResponse for OAuthError {
    fn into_response(self) -> Response {
        no_store(self.status, json!({ "error": self.error, "error_description": self.description }))
    }
}

/// Logs a failure on our side as what we were `doing`, and answers
/// `server_error`.
trait OrServer<T> {
    fn or_server(self, doing: &str) -> Result<T, OAuthError>;
}

impl<T, E: Display> OrServer<T> for Result<T, E> {
    fn or_server(self, doing: &str) -> Result<T, OAuthError> {
        self.map_err(|err| {
            tracing::error!("{doing}: {err}");
            OAuthError::server()
        })
    }
}

/// Logs a failure on our side as what we were `doing`, and shows the page
/// saying so.
fn page_broken(doing: &str, err: impl Display) -> Response {
    tracing::error!("{doing}: {err}");
    error_page("Something went wrong on our side. Try again in a moment.")
}

/// A plain page saying why a sign-in stopped, for when there's nowhere safe
/// to send the browser back to.
fn error_page(message: &str) -> Response {
    let message = html_escape(message);
    let page = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>Couldn't connect the app · SandHouse</title>\
         <style>body{{font:16px/1.5 system-ui,sans-serif;max-width:32rem;margin:15vh auto;padding:0 1rem;color:#222;background:#fff}}\
         @media (prefers-color-scheme:dark){{body{{color:#eee;background:#161616}}a{{color:#9cf}}}}</style></head>\
         <body><h1>Couldn't connect the app</h1><p>{message}</p><p><a href=\"/\">Go to SandHouse</a></p></body></html>"
    );
    let headers = [
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        (
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'"),
        ),
    ];
    (StatusCode::BAD_REQUEST, headers, Html(page)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_in_goes_back_only_to_authorize_or_an_invite() {
        let code = "a".repeat(models::invite::CODE_CHARS);
        assert!(is_return("/oauth/authorize?client_id=x"));
        assert!(is_return(&format!("/invite/{code}")));
        assert!(!is_return(&format!("/invite/{code}/../../evil")));
        assert!(!is_return("/invite/short"));
        assert!(!is_return("//evil.example/oauth/authorize?"));
        assert!(!is_return("/boards"));
    }

    #[test]
    fn redirect_uris_are_https_loopback_or_an_apps_own_scheme() {
        assert!(check_redirect_uri("https://claude.ai/api/mcp/auth_callback").is_ok());
        assert!(check_redirect_uri("http://localhost:33418/callback").is_ok());
        assert!(check_redirect_uri("http://127.0.0.1/callback").is_ok());
        assert!(check_redirect_uri("cursor://anysphere.cursor-retrieval/oauth/callback").is_ok());
        assert!(check_redirect_uri("http://example.com/callback").is_err());
        assert!(check_redirect_uri("https://example.com/cb#frag").is_err());
        assert!(check_redirect_uri("javascript:alert(1)").is_err());
        assert!(check_redirect_uri("data:text/html,hi").is_err());
        assert!(check_redirect_uri("not a url").is_err());
    }

    #[test]
    fn loopback_redirects_match_on_any_port_and_nothing_else_does() {
        assert!(redirect_matches("https://claude.ai/api/mcp/auth_callback", "https://claude.ai/api/mcp/auth_callback"));
        assert!(redirect_matches("http://localhost/callback", "http://localhost:51234/callback"));
        assert!(redirect_matches("http://127.0.0.1:3000/callback", "http://127.0.0.1:4000/callback"));
        assert!(!redirect_matches("http://localhost/callback", "http://localhost:51234/other"));
        assert!(!redirect_matches("http://localhost/callback", "http://127.0.0.1:51234/callback"));
        assert!(!redirect_matches(
            "https://claude.ai/api/mcp/auth_callback",
            "https://claude.ai:8443/api/mcp/auth_callback"
        ));
        assert!(!redirect_matches("https://app.example/cb", "https://app.example/cb?x=1"));
    }

    #[test]
    fn pkce_checks_the_verifier_against_the_challenge() {
        // RFC 7636, appendix B.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert!(pkce_matches(verifier, challenge));
        assert!(!pkce_matches("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXX", challenge));
        assert!(!pkce_matches("short", challenge));
    }

    #[test]
    fn app_names_are_cleaned_up() {
        assert_eq!(clean_name("  Claude\n Code  "), "Claude Code");
        assert_eq!(clean_name(""), "An unnamed app");
        assert_eq!(clean_name(&"x".repeat(300)).chars().count(), 100);
    }

    #[test]
    fn basic_auth_gives_the_client_id() {
        let mut headers = HeaderMap::new();
        let value = format!("Basic {}", STANDARD.encode("sh_client_abc:secret"));
        headers.insert(header::AUTHORIZATION, value.parse().unwrap());
        assert_eq!(basic_client_id(&headers).as_deref(), Some("sh_client_abc"));
    }

    #[test]
    fn only_our_authorize_page_is_returned_to() {
        let jar = CookieJar::new().add(Cookie::new(RETURN_COOKIE, "/oauth/authorize?client_id=x"));
        assert_eq!(take_return(jar).1.as_deref(), Some("/oauth/authorize?client_id=x"));
        let jar = CookieJar::new().add(Cookie::new(RETURN_COOKIE, "https://evil.example/"));
        assert_eq!(take_return(jar).1, None);
    }
}
