//! Adding SandHouse to an assistant's MCP servers, and taking it out: the
//! entry `sandhouse`, which starts this program with `--mcp <assistant>`.
//!
//! Claude Desktop and Cursor keep theirs in a JSON file, changed here in
//! place (everything else in it kept). Claude Code's are in a file it
//! rewrites itself while running, so it's asked to (`claude mcp add`),
//! or, when its command can't be found, shown the command to run.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::{Map, Value, json};

use super::Assistant;

/// The name SandHouse goes by among an assistant's servers.
const SERVER: &str = "sandhouse";

/// What's left to do once SandHouse is added.
#[derive(Clone, PartialEq, Debug)]
pub enum Setup {
    /// Nothing: it's there next time the assistant starts a chat.
    Done,
    /// Restart the assistant.
    Restart,
    /// Run this in a terminal (Claude Code's command wasn't found).
    RunThis(String),
}

/// Whether `assistant` looks installed here.
pub fn installed(assistant: Assistant) -> bool {
    match assistant {
        Assistant::ClaudeCode => {
            claude_command().is_some() || dirs::home_dir().is_some_and(|home| home.join(".claude").is_dir())
        }
        _ => config_file(assistant).and_then(|file| file.parent().map(Path::is_dir)).unwrap_or(false),
    }
}

/// The JSON file holding `assistant`'s MCP servers, for those that have one.
fn config_file(assistant: Assistant) -> Option<PathBuf> {
    match assistant {
        // ~/Library/Application Support, %APPDATA%, ~/.config.
        Assistant::ClaudeDesktop => Some(dirs::config_dir()?.join("Claude").join("claude_desktop_config.json")),
        Assistant::Cursor => Some(dirs::home_dir()?.join(".cursor").join("mcp.json")),
        Assistant::ClaudeCode => None,
    }
}

/// Adds SandHouse to `assistant`'s servers, as `program --mcp <assistant>`;
/// any `sandhouse` it had (an HTTP one, say) is replaced.
pub fn add(assistant: Assistant, program: &Path) -> Result<Setup, String> {
    let args = ["--mcp", assistant.slug()];
    let Some(file) = config_file(assistant) else {
        return Ok(add_to_claude_code(program, &args));
    };
    change_servers(&file, |servers| {
        servers.insert(SERVER.into(), json!({ "command": program.to_string_lossy(), "args": args }));
    })?;
    Ok(if assistant == Assistant::ClaudeDesktop { Setup::Restart } else { Setup::Done })
}

/// Takes SandHouse out of `assistant`'s servers, if it's ours (started
/// with `--mcp`); one set up some other way stays.
pub fn remove(assistant: Assistant) -> Result<(), String> {
    let Some(file) = config_file(assistant) else {
        if let Some(claude) = claude_command()
            && claude_code_server_is_ours(&claude)
        {
            let _ = Command::new(claude).args(["mcp", "remove", "--scope", "user", SERVER]).output();
        }
        return Ok(());
    };
    if !file.exists() {
        return Ok(());
    }
    change_servers(&file, |servers| {
        if servers.get(SERVER).is_some_and(is_ours) {
            servers.remove(SERVER);
        }
    })
}

fn is_ours(server: &Value) -> bool {
    server["args"].as_array().is_some_and(|args| args.first().and_then(Value::as_str) == Some("--mcp"))
}

/// Changes the `mcpServers` of the JSON file at `file` (made if missing),
/// keeping everything else; refuses a file that isn't JSON rather than
/// write over it.
fn change_servers(file: &Path, change: impl FnOnce(&mut Map<String, Value>)) -> Result<(), String> {
    let shown = file.display();
    let mut config = match fs::read_to_string(file) {
        Ok(text) if text.trim().is_empty() => json!({}),
        Ok(text) => serde_json::from_str::<Value>(&text)
            .map_err(|err| format!("{shown} isn't JSON the app can read ({err}); fix it and try again"))?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(err) => return Err(format!("Couldn't read {shown}: {err}")),
    };
    let Some(root) = config.as_object_mut() else {
        return Err(format!("{shown} isn't a JSON object; fix it and try again"));
    };
    let servers = root.entry("mcpServers").or_insert_with(|| json!({}));
    let Some(servers) = servers.as_object_mut() else {
        return Err(format!("mcpServers in {shown} isn't an object; fix it and try again"));
    };
    change(servers);
    let text = serde_json::to_string_pretty(&config).map_err(|err| err.to_string())?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|err| format!("Couldn't make {}: {err}", dir.display()))?;
    }
    // Written beside it, then moved over it: never half a file.
    let partial = file.with_extension("json.sandhouse");
    fs::write(&partial, text + "\n")
        .and_then(|_| fs::rename(&partial, file))
        .map_err(|err| format!("Couldn't write {shown}: {err}"))
}

/// Asks Claude Code to add SandHouse for every project (`--scope user`).
fn add_to_claude_code(program: &Path, args: &[&str]) -> Setup {
    let command_line = || {
        let mut line = format!("claude mcp add --scope user {SERVER} -- \"{}\"", program.display());
        for arg in args {
            line.push(' ');
            line.push_str(arg);
        }
        line
    };
    let Some(claude) = claude_command() else {
        return Setup::RunThis(command_line());
    };
    // Replacing what's there: `add` refuses a name it has.
    let _ = Command::new(&claude).args(["mcp", "remove", "--scope", "user", SERVER]).output();
    let added =
        Command::new(&claude).args(["mcp", "add", "--scope", "user", SERVER, "--"]).arg(program).args(args).output();
    match added {
        Ok(out) if out.status.success() => Setup::Done,
        _ => Setup::RunThis(command_line()),
    }
}

/// Whether Claude Code's `sandhouse` is ours, by what `claude mcp get`
/// says it runs.
fn claude_code_server_is_ours(claude: &Path) -> bool {
    Command::new(claude)
        .args(["mcp", "get", SERVER])
        .output()
        .ok()
        .is_some_and(|out| out.status.success() && String::from_utf8_lossy(&out.stdout).contains("--mcp"))
}

/// Claude Code's command. Apps started from the dock or a menu don't get
/// the shell's PATH, so also where its installers put it.
fn claude_command() -> Option<PathBuf> {
    let name = if cfg!(windows) { "claude.exe" } else { "claude" };
    let on_path = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).map(|dir| dir.join(name)).collect::<Vec<_>>())
        .unwrap_or_default();
    let home = dirs::home_dir();
    let usual = [
        home.as_ref().map(|home| home.join(".local").join("bin").join(name)),
        home.as_ref().map(|home| home.join(".claude").join("local").join(name)),
        home.as_ref().map(|home| home.join(".npm-global").join("bin").join(name)),
        Some(PathBuf::from("/opt/homebrew/bin").join(name)),
        Some(PathBuf::from("/usr/local/bin").join(name)),
    ];
    on_path.into_iter().chain(usual.into_iter().flatten()).find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sandhouse-clients-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("mcp.json")
    }

    #[test]
    fn adding_keeps_what_else_is_there_and_removing_only_takes_ours() {
        let file = scratch("keep");
        fs::write(&file, r#"{"theme":"dark","mcpServers":{"other":{"command":"x"}}}"#).unwrap();
        change_servers(&file, |servers| {
            servers.insert(SERVER.into(), json!({ "command": "/app", "args": ["--mcp", "cursor"] }));
        })
        .unwrap();
        let config: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(config["theme"], "dark");
        assert_eq!(config["mcpServers"]["other"]["command"], "x");
        assert!(is_ours(&config["mcpServers"][SERVER]));
        assert!(!is_ours(&json!({ "url": "https://sandhouse.app/mcp" })));
    }

    #[test]
    fn a_missing_file_is_made_and_one_that_isnt_json_is_left_alone() {
        let file = scratch("missing");
        let _ = fs::remove_file(&file);
        change_servers(&file, |servers| {
            servers.insert(SERVER.into(), json!({}));
        })
        .unwrap();
        assert!(fs::read_to_string(&file).unwrap().contains(SERVER));

        let broken = scratch("broken");
        fs::write(&broken, "{ not json").unwrap();
        assert!(change_servers(&broken, |_| {}).is_err());
        assert_eq!(fs::read_to_string(&broken).unwrap(), "{ not json");
    }
}
