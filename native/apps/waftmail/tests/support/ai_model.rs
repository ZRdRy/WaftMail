//! A loopback OpenAI-compatible chat model for the AI end-to-end tests: it records every
//! request (path, `Authorization`, the JSON body) and answers as the test says, whole, as a
//! server-sent event stream (piece by piece, optionally slowly, or never finishing so a test
//! can stop it), or with an HTTP error. Nothing leaves the machine.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// One request the model was sent.
#[derive(Clone, Debug)]
pub struct Asked {
    pub path: String,
    pub authorization: Option<String>,
    pub body: serde_json::Value,
}

impl Asked {
    fn message(&self, role: &str) -> String {
        self.body["messages"]
            .as_array()
            .and_then(|m| m.iter().find(|m| m["role"] == role))
            .and_then(|m| m["content"].as_str())
            .unwrap_or_default()
            .to_owned()
    }

    pub fn system(&self) -> String {
        self.message("system")
    }

    pub fn user(&self) -> String {
        self.message("user")
    }

    pub fn model(&self) -> &str {
        self.body["model"].as_str().unwrap_or_default()
    }

    pub fn streamed(&self) -> bool {
        self.body["stream"].as_bool().unwrap_or(false)
    }

    /// The key sent, without `Bearer `.
    pub fn key(&self) -> Option<&str> {
        self.authorization.as_deref().map(|a| a.trim_start_matches("Bearer ").trim())
    }
}

/// How the model answers one request.
#[derive(Clone, Debug)]
pub enum Reply {
    /// The whole answer, as a stream if one was asked for (in pieces of `chunk` characters,
    /// `pause` apart), else as one JSON response.
    Text { content: String, chunk: usize, pause: Duration, progress: Option<Progress> },
    /// These pieces streamed, then the stream left open until the app hangs up.
    Hang { pieces: Vec<String> },
    /// An HTTP error with this JSON body.
    Status(u16, serde_json::Value),
}

impl Reply {
    pub fn text(content: impl Into<String>) -> Reply {
        Reply::Text { content: content.into(), chunk: 4, pause: Duration::from_millis(15), progress: None }
    }
}

/// Backpressure for a streamed answer. At each wire offset wait for the
/// corresponding number of visible bytes in the real window before continuing.
#[derive(Clone, Debug)]
pub struct Progress {
    pub checkpoints: Vec<(usize, usize)>,
    pub visible: Arc<Mutex<mpsc::Receiver<usize>>>,
    pub deadline: Instant,
}

type Answer = dyn Fn(&Asked) -> Reply + Send + Sync;

pub struct AiModel {
    pub port: u16,
    pub asked: Arc<Mutex<Vec<Asked>>>,
    /// How many hung streams the app has hung up on.
    pub hung_up: Arc<Mutex<usize>>,
}

impl AiModel {
    pub fn start(answer: impl Fn(&Asked) -> Reply + Send + Sync + 'static) -> AiModel {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let hung_up = Arc::new(Mutex::new(0));
        let answer: Arc<Answer> = Arc::new(answer);
        let (log, hung) = (asked.clone(), hung_up.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let (log, hung, answer) = (log.clone(), hung.clone(), answer.clone());
                std::thread::spawn(move || serve(stream, &log, &hung, &*answer));
            }
        });
        AiModel { port, asked, hung_up }
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    pub fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }
}

fn serve(stream: TcpStream, log: &Mutex<Vec<Asked>>, hung_up: &Mutex<usize>, answer: &Answer) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut stream = stream;
    loop {
        let mut first = String::new();
        if reader.read_line(&mut first).unwrap_or(0) == 0 {
            return;
        }
        let path = first.split_whitespace().nth(1).unwrap_or_default().to_owned();
        let (mut length, mut authorization) = (0usize, None);
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().unwrap_or(0);
                }
                if name.eq_ignore_ascii_case("authorization") {
                    authorization = Some(value.trim().to_owned());
                }
            }
        }
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        let asked = Asked { path, authorization, body: serde_json::from_slice(&body).unwrap_or_default() };
        log.lock().unwrap().push(asked.clone());
        let streamed = asked.streamed();
        match answer(&asked) {
            Reply::Status(status, body) => {
                let body = body.to_string();
                let head = format!("HTTP/1.1 {status} Refused\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n", body.len());
                if stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(body.as_bytes())).is_err() {
                    return;
                }
            }
            Reply::Text { content, .. } if !streamed => {
                let body = serde_json::json!({"choices": [{"message": {"role": "assistant", "content": content}}]}).to_string();
                let head = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n", body.len());
                if stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(body.as_bytes())).is_err() {
                    return;
                }
            }
            Reply::Text { content, chunk, pause, progress } => {
                let chars: Vec<char> = content.chars().collect();
                let pieces: Vec<String> = chars.chunks(chunk.max(1)).map(|c| c.iter().collect()).collect();
                let _ = stream_pieces(&mut stream, &pieces, pause, true, progress);
                return;
            }
            Reply::Hang { pieces } => {
                if stream_pieces(&mut stream, &pieces, Duration::from_millis(15), false, None).is_ok() {
                    // Open until the app hangs up, with a keep-alive every 50ms. The hang-up is
                    // seen as it happens, by the read ending (or being reset), not only by a
                    // later write failing: those writes come after sleeps, which a loaded
                    // machine stretches (CI's ran 12–24 times long), past the moment the test
                    // reads the count.
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
                    let mut byte = [0u8; 1];
                    for _ in 0..1200 {
                        let gone = match reader.read(&mut byte) {
                            Ok(0) => true,
                            Ok(_) => false,
                            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                                stream.write_all(b": keep-alive\n\n").and_then(|_| stream.flush()).is_err()
                            }
                            Err(_) => true,
                        };
                        if gone {
                            *hung_up.lock().unwrap() += 1;
                            return;
                        }
                    }
                }
                return;
            }
        }
    }
}

/// A server-sent event stream of `pieces` (closed after `[DONE]` when `done`).
fn stream_pieces(stream: &mut TcpStream, pieces: &[String], pause: Duration, done: bool, progress: Option<Progress>) -> std::io::Result<()> {
    stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\nconnection: close\r\n\r\n")?;
    stream.write_all(b"data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n")?;
    let (mut sent, mut visible) = (0, 0);
    for piece in pieces {
        let event = serde_json::json!({"choices": [{"delta": {"content": piece}}]});
        stream.write_all(format!("data: {event}\n\n").as_bytes())?;
        stream.flush()?;
        if let Some(ref progress) = progress {
            let before = sent;
            sent += piece.len();
            for &(offset, expected) in &progress.checkpoints {
                if before < offset && offset <= sent {
                    while visible < expected {
                        let remaining = progress.deadline.saturating_duration_since(Instant::now());
                        visible = progress.visible.lock().unwrap().recv_timeout(remaining)
                            .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "window did not show the streamed text"))?;
                    }
                }
            }
        }
        std::thread::sleep(pause);
    }
    if done {
        stream.write_all(b"data: [DONE]\n\n")?;
        stream.flush()?;
    }
    Ok(())
}
