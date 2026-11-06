//! One copy of the desktop app at a time, on Windows and Linux. Launching
//! it again (from the menu, a pinned icon, or a notification the desktop
//! opens it for) brings the open window forward instead of opening a
//! second one, which would show every notification twice and fight over
//! `window.json`. On the Mac the system already does this for a `.app`.
//!
//! The first copy listens on a local socket (Linux: in `$XDG_RUNTIME_DIR`,
//! else the data folder) or named pipe (Windows); a second one finds it
//! there, says "show", waits for the answer and quits. If nothing answers
//! (a socket left by a copy that crashed, or one that's hung), it runs
//! anyway. The name has the server in it, so a dev build and the installed
//! app don't get in each other's way.
//!
//! Updating itself (`native::update`) starts the new version before this
//! one quits, so it lets go first (`release`).

use dioxus::prelude::*;
use tokio::sync::Notify;

/// Another copy was launched: show the window.
static SHOW: Notify = Notify::const_new();

/// What a second copy sends, and what the first answers.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
const HELLO: &[u8] = b"show\n";
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
const ANSWER: &[u8] = b"k";

/// Before launch: false if another copy is open, which has been told to
/// show itself, so this one should quit. True when this is the one (and
/// when it can't tell: it never stops the app opening).
pub fn claim() -> bool {
    #[cfg(any(target_os = "linux", windows))]
    return imp::claim(&key(super::server_url()));
    #[cfg(not(any(target_os = "linux", windows)))]
    true
}

/// Lets a new copy be the one, for an update that starts it before this
/// one has quit.
pub fn release() {
    #[cfg(target_os = "linux")]
    imp::release();
}

/// Brings the window forward when another copy was launched. Once, at the
/// top of the app.
pub fn use_handoff() {
    use_future(|| async {
        loop {
            SHOW.notified().await;
            super::notify::bring_to_front();
        }
    });
}

/// The server, made safe for a file or pipe name, and short enough for a
/// socket's path.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
fn key(server: &str) -> String {
    let server = server.split_once("://").map_or(server, |(_, rest)| rest);
    server.chars().take(48).map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

#[cfg(target_os = "linux")]
mod imp {
    use std::{
        io::{ErrorKind, Read, Write},
        os::unix::net::{UnixListener, UnixStream},
        path::{Path, PathBuf},
        sync::Mutex,
        time::Duration,
    };

    use super::{ANSWER, HELLO, SHOW};

    /// The socket this copy listens on, until it lets go.
    static SOCKET: Mutex<Option<PathBuf>> = Mutex::new(None);

    pub fn claim(key: &str) -> bool {
        let Some(path) = path(key) else { return true };
        match UnixListener::bind(&path) {
            Ok(listener) => listen(listener, path),
            Err(err) if err.kind() == ErrorKind::AddrInUse => {
                if hand_off(&path) {
                    return false;
                }
                // Left by a copy that's gone (or isn't answering): take it.
                let _ = std::fs::remove_file(&path);
                if let Ok(listener) = UnixListener::bind(&path) {
                    listen(listener, path);
                }
            }
            Err(err) => eprintln!("sandhouse: can't listen for other copies: {err}"),
        }
        true
    }

    pub fn release() {
        if let Some(path) = SOCKET.lock().unwrap().take() {
            let _ = std::fs::remove_file(path);
        }
    }

    fn path(key: &str) -> Option<PathBuf> {
        let dir = match dirs::runtime_dir() {
            Some(dir) => dir,
            None => dirs::data_local_dir()?.join("sandhouse"),
        };
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir.join(format!("sandhouse-{key}.sock")))
    }

    /// Whether a copy already listening there said it would show itself.
    fn hand_off(path: &Path) -> bool {
        let Ok(mut stream) = UnixStream::connect(path) else { return false };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let mut answer = [0u8; 1];
        stream.write_all(HELLO).is_ok() && stream.read_exact(&mut answer).is_ok() && answer == ANSWER
    }

    fn listen(listener: UnixListener, path: PathBuf) {
        *SOCKET.lock().unwrap() = Some(path);
        let spawned = std::thread::Builder::new().name("sandhouse-instance".into()).spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let mut hello = [0u8; 5];
                if stream.read_exact(&mut hello).is_ok() && hello == HELLO {
                    let _ = stream.write_all(ANSWER);
                    SHOW.notify_one();
                }
            }
        });
        if let Err(err) = spawned {
            eprintln!("sandhouse: can't listen for other copies: {err}");
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::time::Duration;

    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions},
        runtime::{Builder, Runtime},
    };

    use super::{ANSWER, HELLO, SHOW};

    /// All of a pipe's instances are busy: try again in a moment.
    const ERROR_PIPE_BUSY: i32 = 231;

    pub fn claim(key: &str) -> bool {
        let name = pipe_name(key);
        let Ok(runtime) = Builder::new_current_thread().enable_io().enable_time().build() else {
            return true;
        };
        // Only the first copy can make the pipe's first instance.
        let first = {
            let _inside = runtime.enter();
            ServerOptions::new().first_pipe_instance(true).create(&name)
        };
        match first {
            Ok(server) => {
                listen(runtime, server, name);
                true
            }
            Err(_) => !runtime.block_on(hand_off(&name)),
        }
    }

    /// Per user: pipe names are shared by everyone signed in to the machine.
    fn pipe_name(key: &str) -> String {
        let user = std::env::var("USERNAME").unwrap_or_default();
        let user: String = user.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        format!(r"\\.\pipe\app.sandhouse.{user}.{key}")
    }

    /// Whether a copy already listening there said it would show itself.
    async fn hand_off(name: &str) -> bool {
        let talk = async {
            let mut pipe = loop {
                match ClientOptions::new().open(name) {
                    Ok(pipe) => break pipe,
                    Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY) => {}
                    Err(err) => return Err(err),
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            };
            pipe.write_all(HELLO).await?;
            let mut answer = [0u8; 1];
            pipe.read_exact(&mut answer).await?;
            Ok::<_, std::io::Error>(answer == ANSWER)
        };
        matches!(tokio::time::timeout(Duration::from_secs(2), talk).await, Ok(Ok(true)))
    }

    /// Answers other copies, on a thread of its own, for as long as the app
    /// runs.
    fn listen(runtime: Runtime, server: NamedPipeServer, name: String) {
        let spawned = std::thread::Builder::new().name("sandhouse-instance".into()).spawn(move || {
            runtime.block_on(async move {
                let mut server = server;
                loop {
                    if server.connect().await.is_err() {
                        // A client that came and went: wait for the next on a
                        // fresh instance.
                        match ServerOptions::new().create(&name) {
                            Ok(next) => server = next,
                            Err(_) => return,
                        }
                        continue;
                    }
                    let mut client = server;
                    // The next instance, before this one's answered, so
                    // there's always one to connect to.
                    server = match ServerOptions::new().create(&name) {
                        Ok(next) => next,
                        Err(_) => return,
                    };
                    let mut hello = [0u8; 5];
                    let read = tokio::time::timeout(Duration::from_secs(1), client.read_exact(&mut hello)).await;
                    if matches!(read, Ok(Ok(_))) && hello == HELLO {
                        let _ = client.write_all(ANSWER).await;
                        SHOW.notify_one();
                    }
                }
            });
        });
        if let Err(err) = spawned {
            eprintln!("sandhouse: can't listen for other copies: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::key;

    #[test]
    fn keys_are_plain_and_short() {
        assert_eq!(key("https://sandhouse.app"), "sandhouse_app");
        assert_eq!(key("http://localhost:8035"), "localhost_8035");
        assert_eq!(key(&format!("https://{}", "a".repeat(100))).len(), 48);
    }
}
