//! The server's end of the control channel: one connection to the running Catamaran, opened on
//! first use and kept, re-opened if Catamaran restarts. Requests go one at a time.

use catamaran_core::control::{ControlError, Request, Response};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;

/// The user may take a while to answer "allow AI control?".
const HELLO_WAIT: Duration = Duration::from_secs(200);
/// A bit more than the app gives its window.
const ANSWER_WAIT: Duration = Duration::from_secs(30);

pub struct Link {
    pipe: String,
    client: String,
    conn: Mutex<Option<Conn>>,
}

/// The connection: a named pipe on Windows, a Unix socket on macOS and Linux
/// (`catamaran_core::control`).
#[cfg(windows)]
type Pipe = tokio::net::windows::named_pipe::NamedPipeClient;
#[cfg(unix)]
type Pipe = tokio::net::UnixStream;

struct Conn {
    reader: BufReader<tokio::io::ReadHalf<Pipe>>,
    writer: tokio::io::WriteHalf<Pipe>,
    next_id: u64,
}

impl Link {
    pub fn new(pipe: String, client: String) -> Self {
        Self { pipe, client, conn: Mutex::new(None) }
    }

    /// Sends one request to the window and returns its result.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, ControlError> {
        let mut guard = self.conn.lock().await;
        // A connection from an earlier Catamaran run fails on first use; then connect afresh once.
        for attempt in 0..2 {
            if guard.is_none() {
                *guard = Some(self.connect().await?);
            }
            let conn = guard.as_mut().expect("connected");
            match conn.request(method, params.clone(), ANSWER_WAIT).await {
                Ok(answer) => return answer,
                Err(e) if attempt == 0 && e.kind == "failed" => *guard = None,
                Err(e) => {
                    *guard = None;
                    return Err(e);
                }
            }
        }
        Err(ControlError::new("failed", "Lost the connection to Catamaran"))
    }

    #[cfg(windows)]
    async fn connect(&self) -> Result<Conn, ControlError> {
        use tokio::net::windows::named_pipe::ClientOptions;
        const ERROR_PIPE_BUSY: i32 = 231;
        let mut tries = 0;
        let pipe = loop {
            match ClientOptions::new().open(&self.pipe) {
                Ok(p) => break p,
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && tries < 40 => {
                    tries += 1;
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err(ControlError::new("not_running", "Catamaran isn't running"));
                }
                Err(e) => return Err(ControlError::new("failed", format!("Can't reach Catamaran: {e}"))),
            }
        };
        self.hello(pipe).await
    }

    /// macOS and Linux: no socket file, or one nobody listens on, means Catamaran isn't running.
    #[cfg(unix)]
    async fn connect(&self) -> Result<Conn, ControlError> {
        use std::io::ErrorKind;
        match tokio::net::UnixStream::connect(&self.pipe).await {
            Ok(stream) => self.hello(stream).await,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
                Err(ControlError::new("not_running", "Catamaran isn't running"))
            }
            Err(e) => Err(ControlError::new("failed", format!("Can't reach Catamaran: {e}"))),
        }
    }

    async fn hello(&self, pipe: Pipe) -> Result<Conn, ControlError> {
        let (read, write) = tokio::io::split(pipe);
        let mut conn = Conn { reader: BufReader::new(read), writer: write, next_id: 1 };
        // The window asks its user here, unless they chose "always" or "never".
        conn.request("hello", json!({ "client": self.client }), HELLO_WAIT).await??;
        Ok(conn)
    }
}

impl Conn {
    /// Outer error: the connection broke (`failed`) or timed out; inner: the window's answer.
    async fn request(&mut self, method: &str, params: Value, wait: Duration) -> Result<Result<Value, ControlError>, ControlError> {
        let id = self.next_id;
        self.next_id += 1;
        let mut line = serde_json::to_string(&Request { id, method: method.to_string(), params })
            .map_err(|e| ControlError::new("failed", e.to_string()))?;
        line.push('\n');
        let broken = |e: std::io::Error| ControlError::new("failed", format!("Lost the connection to Catamaran: {e}"));
        self.writer.write_all(line.as_bytes()).await.map_err(broken)?;
        self.writer.flush().await.map_err(broken)?;
        let read = async {
            loop {
                let mut text = String::new();
                if self.reader.read_line(&mut text).await.map_err(broken)? == 0 {
                    return Err(ControlError::new("failed", "Catamaran closed the connection"));
                }
                let response: Response =
                    serde_json::from_str(&text).map_err(|e| ControlError::new("failed", format!("Bad answer from Catamaran: {e}")))?;
                if response.id != id {
                    continue; // an answer to a request that timed out earlier
                }
                return Ok(match (response.result, response.error) {
                    (_, Some(error)) => Err(error),
                    (Some(result), None) => Ok(result),
                    (None, None) => Ok(Value::Null),
                });
            }
        };
        match tokio::time::timeout(wait, read).await {
            Ok(answer) => answer,
            Err(_) => Err(ControlError::new("timeout", format!("Catamaran didn't answer \"{method}\" in time"))),
        }
    }
}
