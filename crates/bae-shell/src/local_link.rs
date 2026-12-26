//! What a panel in another program on this computer talks to. It finds the port and a token made
//! at every launch in a file in the state folder, readable by the current user only. Requests are
//! one JSON object posted to `/link`, as plain text: a page of CEP's needs no leave for that, and
//! the token is in the object.

use std::io::{self, BufReader};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bae_agent::http::{self, Response};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value as Json;

use crate::agent_host::{EndpointFile, write_private};

/// How long an idle panel keeps its connection.
const IDLE: Duration = Duration::from_secs(600);

/// Whose panel it is.
#[derive(Clone, Copy)]
pub struct Panel {
    pub program: &'static str,
    /// The file with the port and the token.
    pub file: &'static str,
    /// Of the threads that answer.
    pub stack: usize,
}

#[derive(Deserialize)]
struct Token {
    token: String,
}

struct Door {
    panel: Panel,
    port: u16,
    token: String,
    stop: AtomicBool,
}

/// The running link; ends when dropped, and the file goes with it.
pub struct LocalLink {
    door: Arc<Door>,
    file: PathBuf,
}

impl LocalLink {
    /// `act` answers what the panel asks, each connection on a thread of its own.
    pub fn start<R: DeserializeOwned>(
        dir: &Path,
        panel: Panel,
        act: impl Fn(&R) -> Json + Send + Sync + 'static,
    ) -> io::Result<LocalLink> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let door = Arc::new(Door {
            panel,
            port: listener.local_addr()?.port(),
            token: http::new_token(),
            stop: AtomicBool::new(false),
        });
        let info = EndpointFile {
            url: format!("http://127.0.0.1:{}/link", door.port),
            port: door.port,
            token: door.token.clone(),
            pid: std::process::id(),
        };
        let (accept, act) = (door.clone(), Arc::new(act));
        let name = panel.program.to_lowercase();
        let thread = std::thread::Builder::new().name(format!("{name} link"));
        thread.spawn(move || {
            for stream in listener.incoming() {
                if accept.stop.load(Ordering::Relaxed) {
                    break;
                }
                let (Ok(stream), door, act) = (stream, accept.clone(), act.clone()) else {
                    continue;
                };
                let thread = std::thread::Builder::new()
                    .name(format!("{name} panel"))
                    .stack_size(panel.stack);
                let _ = thread.spawn(move || {
                    if let Err(error) = serve(&door, &*act, stream) {
                        tracing::debug!("the {} panel's connection: {error}", panel.program);
                    }
                });
            }
        })?;
        let file = dir.join(panel.file);
        write_private(&file, &info)?;
        Ok(LocalLink { door, file })
    }

    /// Connections end with the answer they are at.
    pub fn stop(&self) {
        self.door.stop.store(true, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub fn port(&self) -> u16 {
        self.door.port
    }

    #[cfg(test)]
    pub fn token(&self) -> &str {
        &self.door.token
    }
}

impl Drop for LocalLink {
    fn drop(&mut self) {
        self.stop();
        let _ = std::fs::remove_file(&self.file);
        // Wakes the accepting thread.
        let to = SocketAddr::from((Ipv4Addr::LOCALHOST, self.door.port));
        let _ = TcpStream::connect_timeout(&to, Duration::from_millis(100));
    }
}

fn serve<R: DeserializeOwned>(
    door: &Door,
    act: &dyn Fn(&R) -> Json,
    stream: TcpStream,
) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(http::FIRST_REQUEST))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;
    while let Some(request) = http::read_request(&mut reader)? {
        let answer = answer(door, act, &request);
        if answer.status == 200 {
            writer.set_read_timeout(Some(IDLE))?;
        }
        let close = answer.status != 200;
        http::write_response(&mut writer, &answer, close)?;
        if close || door.stop.load(Ordering::Relaxed) {
            break;
        }
    }
    Ok(())
}

fn answer<R: DeserializeOwned>(
    door: &Door,
    act: &dyn Fn(&R) -> Json,
    request: &http::Request,
) -> Response {
    let Panel { program, file, .. } = door.panel;
    let local = (request.header("host")).is_some_and(|h| http::loopback(h, door.port));
    // A CEP page is a file; a page of the web is not to ask.
    let origin = request.header("origin").unwrap_or("null");
    if !local || !(origin == "null" || origin.starts_with("file:")) {
        return Response::text(403, &format!("only for {program}'s panel on this computer"));
    }
    if request.method != "POST" || request.path != "/link" {
        return Response::text(404, "POST /link");
    }
    let asked = bae_model::read_json::<R>(&request.body);
    let token = bae_model::read_json::<Token>(&request.body);
    let (Ok(asked), Ok(Token { token })) = (asked, token) else {
        return Response::text(400, "one JSON object");
    };
    if !http::same(&token, &door.token) {
        return Response::text(401, &format!("the token is in {file}"));
    }
    let mut answer = Response::json(&act(&asked));
    (answer.headers).push(("Access-Control-Allow-Origin", "*".into()));
    answer
}
