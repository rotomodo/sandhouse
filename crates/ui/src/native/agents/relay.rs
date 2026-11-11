//! `SandHouse --mcp <assistant>`: an MCP server over stdio for an
//! assistant on this computer, which is the server's `/mcp` with the token
//! the app made for it. Each line in is one JSON-RPC message (or batch),
//! sent on as it is; each answer goes back as one line. Nothing is decided
//! here: the tools and who may use them are the server's
//! (`backend::mcp`). Stdout is the protocol, so anything else goes to
//! stderr, which assistants keep as the server's log.

use std::io::{self, BufRead, Write};

use dioxus::fullstack::{
    http::{
        StatusCode,
        header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE},
    },
    reqwest,
};
use serde_json::{Value, json};

use super::{Assistant, connection};
use crate::native::server_url;

/// Answers the assistant until it closes stdin: the exit code.
pub(super) fn serve(assistant: Option<Assistant>) -> i32 {
    let Some(assistant) = assistant else {
        eprintln!("sandhouse: --mcp takes the assistant: claude-code, claude-desktop or cursor");
        return 2;
    };
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("sandhouse: {err}");
            return 1;
        }
    };
    let client = reqwest::Client::new();
    let url = format!("{}/mcp", server_url());
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = runtime.block_on(forward(&client, &url, assistant, &line));
        if let Some(reply) = reply
            && writeln!(stdout, "{reply}").and_then(|_| stdout.flush()).is_err()
        {
            break;
        }
    }
    0
}

/// The server's answer to `message`, or the error to give the assistant;
/// `None` for none (a notification).
async fn forward(client: &reqwest::Client, url: &str, assistant: Assistant, message: &str) -> Option<String> {
    // Read each time: connecting again (a new token) or disconnecting
    // takes effect without restarting the assistant.
    let Some(connection) = connection(assistant) else {
        return error_reply(
            message,
            &format!(
                "{} isn't connected to SandHouse on this computer: in the SandHouse app, open Account → Access tokens and connect it",
                assistant.name()
            ),
        );
    };
    let sent = client
        .post(url)
        .header(AUTHORIZATION, format!("Bearer {}", connection.secret))
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json, text/event-stream")
        .body(message.to_owned())
        .send()
        .await;
    let response = match sent {
        Ok(response) => response,
        Err(err) => {
            return error_reply(message, &format!("couldn't reach SandHouse ({err}); check that you're online"));
        }
    };
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    match status {
        StatusCode::OK => Some(body.trim().replace('\n', " ")),
        StatusCode::ACCEPTED => None,
        StatusCode::UNAUTHORIZED => error_reply(
            message,
            &format!(
                "SandHouse no longer accepts this computer's token for {}: it was revoked. Connect it again in the SandHouse app, under Account → Access tokens",
                assistant.name()
            ),
        ),
        status => error_reply(message, &format!("SandHouse answered {status}: {}", body.trim())),
    }
}

/// A JSON-RPC error answering `message`: for each request in it, or none
/// if it's only notifications.
fn error_reply(message: &str, why: &str) -> Option<String> {
    let error = |id: &Value| json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32603, "message": why } });
    match serde_json::from_str::<Value>(message) {
        Ok(Value::Array(batch)) => {
            let replies: Vec<Value> = batch.iter().filter_map(|one| one.get("id")).map(error).collect();
            (!replies.is_empty()).then(|| Value::Array(replies).to_string())
        }
        Ok(one) => one.get("id").map(|id| error(id).to_string()),
        Err(_) => Some(error(&Value::Null).to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_answer_requests_and_not_notifications() {
        let reply = error_reply(r#"{"jsonrpc":"2.0","id":7,"method":"tools/list"}"#, "no").unwrap();
        let reply: Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(reply["id"], 7);
        assert_eq!(reply["error"]["message"], "no");
        assert_eq!(error_reply(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, "no"), None);
        let batch = error_reply(r#"[{"id":1,"method":"a"},{"method":"b"},{"id":"x","method":"c"}]"#, "no").unwrap();
        let batch: Value = serde_json::from_str(&batch).unwrap();
        assert_eq!(batch.as_array().map(Vec::len), Some(2));
        assert_eq!(error_reply("not json", "no").map(|reply| reply.contains("null")), Some(true));
    }
}
