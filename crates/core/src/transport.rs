//! HTTP GET with one control request in flight at a time, plus a wire log.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use ureq::Agent;

use crate::error::{Error, Result};
use crate::protocol::{self, cmd};

const LOG_CAPACITY: usize = 200;
const MAX_REPLY: u64 = 8 * 1024 * 1024;

/// One control request and its outcome, with secrets masked.
#[derive(Debug, Clone, Serialize)]
pub struct Exchange {
    pub seq: u64,
    pub unix_ms: u64,
    pub url: String,
    pub http_status: Option<u16>,
    pub latency_ms: u64,
    pub body: String,
}

use crate::camera::Sink;

pub(crate) struct Transport {
    pub(crate) agent: Agent,
    gate: Mutex<()>,
    log: Mutex<(u64, VecDeque<Exchange>)>,
    sink: Option<Sink>,
    timeout: Option<Duration>,
}

impl Transport {
    pub(crate) fn new(timeout: Option<Duration>, sink: Option<Sink>) -> Self {
        let agent = Agent::config_builder()
            // Never send camera traffic through a proxy from the environment.
            .proxy(None)
            .http_status_as_error(false)
            .max_redirects(0)
            .max_idle_connections(0)
            .build()
            .new_agent();
        Self {
            agent,
            gate: Mutex::new(()),
            log: Mutex::default(),
            sink,
            timeout,
        }
    }

    pub(crate) fn get(&self, command: u32, url: &str) -> Result<Vec<u8>> {
        let _turn = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let attempts = if protocol::is_query(command) { 2 } else { 1 };
        let mut last = self.once(command, url);
        for _ in 1..attempts {
            if !matches!(last, Err(Error::Unreachable(_))) {
                break;
            }
            last = self.once(command, url);
        }
        last
    }

    fn once(&self, command: u32, url: &str) -> Result<Vec<u8>> {
        let timeout = self.timeout.unwrap_or_else(|| protocol::timeout(command));
        let start = Instant::now();
        let outcome = self
            .agent
            .get(url)
            .config()
            .timeout_global(Some(timeout))
            .build()
            .call()
            .and_then(|mut r| {
                let status = r.status().as_u16();
                let body = r.body_mut().with_config().limit(MAX_REPLY).read_to_vec()?;
                Ok((status, body))
            });
        let latency_ms = start.elapsed().as_millis() as u64;
        match outcome {
            Ok((status, body)) => {
                let text = if body.starts_with(b"<") || body.starts_with(&[0xEF, 0xBB, 0xBF]) {
                    redact_body(&String::from_utf8_lossy(&body))
                } else {
                    format!("<{} bytes of binary data>", body.len())
                };
                self.record(command, url, Some(status), latency_ms, text);
                if status == 200 {
                    Ok(body)
                } else {
                    Err(Error::Http(status))
                }
            }
            Err(e) => {
                self.record(command, url, None, latency_ms, e.to_string());
                Err(Error::Unreachable(e.to_string()))
            }
        }
    }

    fn record(&self, command: u32, url: &str, status: Option<u16>, latency_ms: u64, body: String) {
        let mut log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        log.0 += 1;
        let entry = Exchange {
            seq: log.0,
            unix_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64),
            url: redact_url(command, url),
            http_status: status,
            latency_ms,
            body,
        };
        if let Some(sink) = &self.sink {
            sink(&entry);
        }
        if log.1.len() == LOG_CAPACITY {
            log.1.pop_front();
        }
        log.1.push_back(entry);
    }

    pub(crate) fn history(&self) -> Vec<Exchange> {
        let log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        log.1.iter().cloned().collect()
    }
}

fn redact_url(command: u32, url: &str) -> String {
    match url.split_once("&str=") {
        Some((head, _)) if command == cmd::SET_WIFI_PASSWORD => format!("{head}&str=***"),
        _ => url.to_string(),
    }
}

fn redact_body(body: &str) -> String {
    const OPEN: &str = "<PASSPHRASE>";
    match (body.find(OPEN), body.find("</PASSPHRASE>")) {
        (Some(a), Some(b)) if a + OPEN.len() <= b => {
            format!("{}***{}", &body[..a + OPEN.len()], &body[b..])
        }
        // A truncated or odd document: drop everything after the tag.
        (Some(a), _) => format!("{}***", &body[..a + OPEN.len()]),
        _ => body.to_string(),
    }
}
