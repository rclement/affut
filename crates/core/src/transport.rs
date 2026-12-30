//! HTTP GET with one control request in flight at a time, plus a wire log.
//! Knows nothing about any camera protocol.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use ureq::Agent;

use crate::camera::{MediaStream, Sink};
use crate::error::{Error, Result};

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

pub(crate) struct Request<'a> {
    pub url: &'a str,
    /// What the log shows instead of `url`.
    pub log_url: &'a str,
    pub timeout: Duration,
    /// Try once more after a network error. Only for read-only requests.
    pub retry: bool,
}

pub(crate) struct Transport {
    agent: Agent,
    gate: Mutex<()>,
    log: Mutex<(u64, VecDeque<Exchange>)>,
    sink: Option<Sink>,
    redact: fn(&str) -> String,
}

impl Transport {
    pub(crate) fn new(sink: Option<Sink>, redact: fn(&str) -> String) -> Self {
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
            redact,
        }
    }

    pub(crate) fn get(&self, request: Request) -> Result<Vec<u8>> {
        let _turn = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        match self.once(&request) {
            Err(Error::Unreachable(_)) if request.retry => self.once(&request),
            outcome => outcome,
        }
    }

    fn once(&self, request: &Request) -> Result<Vec<u8>> {
        let start = Instant::now();
        let outcome = self
            .agent
            .get(request.url)
            .config()
            .timeout_global(Some(request.timeout))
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
                    (self.redact)(&String::from_utf8_lossy(&body))
                } else {
                    format!("<{} bytes of binary data>", body.len())
                };
                self.record(request.log_url, Some(status), latency_ms, text);
                if status == 200 {
                    Ok(body)
                } else {
                    Err(Error::Http(status))
                }
            }
            Err(e) => {
                self.record(request.log_url, None, latency_ms, e.to_string());
                Err(Error::Unreachable(e.to_string()))
            }
        }
    }

    /// A streamed download, outside the control queue and the log.
    pub(crate) fn open(&self, url: &str, range: Option<&str>) -> Result<MediaStream> {
        let mut request = self
            .agent
            .get(url)
            .config()
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_recv_response(Some(Duration::from_secs(15)))
            .timeout_recv_body(Some(Duration::from_secs(3600)))
            .build();
        if let Some(range) = range {
            request = request.header("Range", range);
        }
        let response = request
            .call()
            .map_err(|e| Error::Unreachable(e.to_string()))?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        Ok(MediaStream {
            status: response.status().as_u16(),
            content_type: header("content-type"),
            content_length: header("content-length").and_then(|v| v.parse().ok()),
            content_range: header("content-range"),
            body: Box::new(response.into_body().into_reader()),
        })
    }

    fn record(&self, url: &str, status: Option<u16>, latency_ms: u64, body: String) {
        let mut log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        log.0 += 1;
        let entry = Exchange {
            seq: log.0,
            unix_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64),
            url: url.to_string(),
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
