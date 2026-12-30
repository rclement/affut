use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::camera::Camera;

/// Background keep-alive. Stops when dropped.
pub struct Heartbeat {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Camera {
    /// Ping the camera every `interval`, reporting each change of
    /// reachability (and the first result).
    pub fn start_heartbeat(
        &self,
        interval: Duration,
        mut on_change: impl FnMut(bool) + Send + 'static,
    ) -> Heartbeat {
        let camera = self.clone();
        let (stop, stopped) = channel::<()>();
        let thread = std::thread::spawn(move || {
            let mut last = None;
            let mut failures = 0;
            loop {
                let alive = camera.heartbeat().is_ok();
                if last != Some(alive) {
                    on_change(alive);
                    last = Some(alive);
                }
                // Leave a struggling camera alone: back off up to 8 intervals.
                failures = if alive { 0 } else { (failures + 1).min(3) };
                match stopped.recv_timeout(interval * (1 << failures)) {
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    _ => break,
                }
            }
        });
        Heartbeat {
            stop: Some(stop),
            thread: Some(thread),
        }
    }
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
