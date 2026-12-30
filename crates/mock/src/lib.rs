//! A stand-in camera that replays captured replies, for tests and UI work.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use tiny_http::{Header, Request, Response, Server};

#[derive(Debug, Clone, Default)]
pub struct MockOptions {
    /// Ignore `Range` headers.
    pub no_range: bool,
    /// Wait before every reply.
    pub delay: Duration,
    /// Answer the file list as the real camera did without a card.
    pub no_files: bool,
}

#[derive(Default)]
struct State {
    /// Setting values changed since start, by command id.
    values: HashMap<u32, i64>,
    deleted: Vec<String>,
    requests: Vec<String>,
}

pub struct Mock {
    server: Arc<Server>,
    addr: SocketAddr,
    state: Arc<Mutex<State>>,
}

/// Content of every mock media file.
pub fn media_bytes() -> Vec<u8> {
    (0..200_000u32).map(|i| (i % 251) as u8).collect()
}

const PIXEL: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 13, b'I', b'D', b'A', b'T',
    0x78, 0x9C, 0x63, 0x60, 0x60, 0x60, 0xF8, 0x0F, 0, 1, 4, 1, 0, 0x70, 0xF3, 0x4F, 0x3C, 0, 0, 0,
    0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
];

impl Mock {
    /// Listen on `addr` (port 0 picks a free one) in a background thread.
    pub fn start(addr: &str, options: MockOptions) -> std::io::Result<Self> {
        let server = Arc::new(Server::http(addr).map_err(std::io::Error::other)?);
        let addr = server
            .server_addr()
            .to_ip()
            .ok_or_else(|| std::io::Error::other("not an IP address"))?;
        let state = Arc::new(Mutex::new(State::default()));
        let (worker, shared) = (server.clone(), state.clone());
        thread::spawn(move || {
            for request in worker.incoming_requests() {
                thread::sleep(options.delay);
                handle(request, &options, &shared);
            }
        });
        Ok(Self {
            server,
            addr,
            state,
        })
    }

    pub fn host(&self) -> String {
        self.addr.to_string()
    }

    /// Request targets received so far.
    pub fn requests(&self) -> Vec<String> {
        self.state.lock().unwrap().requests.clone()
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.server.unblock();
    }
}

fn handle(request: Request, options: &MockOptions, state: &Mutex<State>) {
    let target = request.url().to_string();
    let mut state = state.lock().unwrap();
    state.requests.push(target.clone());

    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let params: HashMap<&str, &str> = query.split('&').filter_map(|p| p.split_once('=')).collect();
    let cmd: Option<u32> = params.get("cmd").and_then(|c| c.parse().ok());

    let result = if path == "/" {
        match cmd {
            Some(cmd) => {
                let body = reply(cmd, &params, options, &mut state);
                request.respond(Response::from_string(body))
            }
            None => request.respond(Response::empty(404)),
        }
    } else if cmd == Some(4002) {
        request.respond(Response::from_data(PIXEL))
    } else {
        serve_media(request, options)
    };
    // The client going away is not the mock's problem.
    drop(result);
}

fn serve_media(request: Request, options: &MockOptions) -> std::io::Result<()> {
    let data = media_bytes();
    let start = request
        .headers()
        .iter()
        .find(|h| h.field.equiv("Range"))
        .filter(|_| !options.no_range)
        .and_then(|h| h.value.as_str().strip_prefix("bytes="))
        .and_then(|r| r.split('-').next()?.parse::<usize>().ok())
        .filter(|s| *s < data.len());
    match start {
        Some(start) => {
            let range = format!("bytes {start}-{}/{}", data.len() - 1, data.len());
            let header = Header::from_bytes("Content-Range", range).expect("ascii header");
            request.respond(
                Response::from_data(&data[start..])
                    .with_status_code(206)
                    .with_header(header),
            )
        }
        None => request.respond(Response::from_data(data)),
    }
}

fn envelope(cmd: u32, status: i64, extra: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n<Function>\n<Cmd>{cmd}</Cmd>\n<Status>{status}</Status>\n{extra}</Function>"
    )
}

/// The captured "current values" reply with later changes applied.
fn current_values(changes: &HashMap<u32, i64>) -> String {
    let mut cmd = 0;
    include_str!("../fixtures/3014.xml")
        .lines()
        .map(|line| {
            let line = line.trim();
            if let Some(v) = line.strip_prefix("<Cmd>") {
                cmd = v.trim_end_matches("</Cmd>").parse().unwrap_or(0);
            } else if line.starts_with("<Status>")
                && let Some(v) = changes.get(&cmd)
            {
                return format!("<Status>{v}</Status>");
            }
            line.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn reply(cmd: u32, params: &HashMap<&str, &str>, options: &MockOptions, s: &mut State) -> String {
    let fixture = match cmd {
        2016 => include_str!("../fixtures/2016.xml"),
        2019 => return include_str!("../fixtures/2019.xml").replace("192.168.1.254", "127.0.0.1"),
        3012 => include_str!("../fixtures/3012.xml"),
        3014 => return current_values(&s.values),
        3015 if options.no_files => include_str!("../fixtures/3015_empty.xml"),
        3015 => return file_list(&s.deleted),
        3017 => include_str!("../fixtures/3017.xml"),
        3019 => include_str!("../fixtures/3019.xml"),
        3024 => include_str!("../fixtures/3024.xml"),
        3028 => include_str!("../fixtures/3028.xml"),
        3030 => include_str!("../fixtures/3030.xml"),
        3031 => include_str!("../fixtures/3031.xml"),
        3036 => include_str!("../fixtures/3036.xml"),
        8200 => include_str!("../fixtures/8200.xml"),
        3001 if params.get("par") == Some(&"0") => return envelope(cmd, -36, ""),
        4003 => {
            if let Some(path) = params.get("str") {
                s.deleted.push(path.to_string());
            }
            return envelope(cmd, 0, "");
        }
        _ => {
            // Any other command is accepted; `par` is remembered as a value.
            if let Some(v) = params.get("par").and_then(|v| v.parse().ok()) {
                s.values.insert(cmd, v);
            }
            return envelope(cmd, 0, "");
        }
    };
    fixture.to_string()
}

fn file_list(deleted: &[String]) -> String {
    let mut list = include_str!("../fixtures/3015_synthetic.xml").to_string();
    for path in deleted {
        let name = path.rsplit('\\').next().unwrap_or(path);
        let marker = format!("<NAME>{name}</NAME>");
        if let Some(at) = list.find(&marker) {
            let start = list[..at].rfind("<ALLFile>").unwrap_or(at);
            let end = at + list[at..].find("</ALLFile>").map_or(0, |e| e + 10);
            list.replace_range(start..end, "");
        }
    }
    list
}
