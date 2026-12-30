//! H.264 over RTSP, handed to the caller frame by frame, for platforms that
//! decode in hardware and have no ffmpeg.

use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use futures_util::StreamExt;
use retina::client::{
    PlayOptions, ReceiverReportPolicy, Session, SessionGroup, SessionOptions, SetupOptions,
    TcpTransportOptions, Transport,
};
use retina::codec::{CodecItem, FrameFormat, ParametersRef};
use tokio::sync::oneshot;
use tokio::time::timeout;

/// Silence longer than this ends the stream.
const STALL: Duration = Duration::from_secs(10);

pub enum Event<'a> {
    /// Sent before the first frame, and again if the parameters change.
    Format {
        /// `AVCDecoderConfigurationRecord` (the `avcC` box).
        avcc: &'a [u8],
        width: u32,
        height: u32,
    },
    /// One picture as 4-byte length-prefixed NAL units.
    Frame {
        data: &'a [u8],
        keyframe: bool,
        /// Presentation time since the stream started, in 1/90000 s.
        timestamp: i64,
    },
    /// The stream stopped on its own, with the reason.
    Failed(String),
}

/// A running stream. Dropping it ends the RTSP session cleanly, which small
/// cameras need. Do not drop it from inside the event callback.
pub struct LiveStream {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl LiveStream {
    /// `on_event` runs on the stream's own thread.
    pub fn start(
        url: &str,
        mut on_event: impl FnMut(Event) + Send + 'static,
    ) -> Result<Self, String> {
        let url = url::Url::parse(url).map_err(|e| format!("bad stream URL: {e}"))?;
        if url.scheme() != "rtsp" {
            return Err("not an RTSP URL".into());
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let (stop, stopped) = oneshot::channel();
        let thread = std::thread::spawn(move || {
            runtime.block_on(async move {
                let group = Arc::new(SessionGroup::default());
                tokio::select! {
                    _ = stopped => {}
                    result = play(url, group.clone(), &mut on_event) => {
                        if let Err(reason) = result {
                            on_event(Event::Failed(reason));
                        }
                    }
                }
                // The session is dropped by now; let the TEARDOWN go out.
                let _ = timeout(Duration::from_secs(3), group.await_teardown()).await;
            });
        });
        Ok(Self {
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

impl Drop for LiveStream {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

async fn play(
    url: url::Url,
    group: Arc<SessionGroup>,
    on_event: &mut impl FnMut(Event),
) -> Result<(), String> {
    fn text(e: impl std::fmt::Display) -> String {
        e.to_string()
    }
    // Without receiver reports the camera (LIVE555) takes the viewer for gone
    // and resets the connection after 30 s.
    let options = SessionOptions::default()
        .session_group(group)
        .receiver_reports(ReceiverReportPolicy::Always);
    let mut session = timeout(STALL, Session::describe(url, options))
        .await
        .map_err(|_| "the camera did not describe its stream".to_string())?
        .map_err(text)?;
    let video = session
        .streams()
        .iter()
        .position(|s| s.media() == "video" && s.encoding_name() == "h264")
        .ok_or("no H.264 video stream")?;
    let setup = SetupOptions::default()
        .transport(Transport::Tcp(TcpTransportOptions::default()))
        .frame_format(FrameFormat::MP4);
    timeout(STALL, session.setup(video, setup))
        .await
        .map_err(|_| "the camera did not set up the stream".to_string())?
        .map_err(text)?;
    let mut frames = timeout(STALL, session.play(PlayOptions::default()))
        .await
        .map_err(|_| "the camera did not start the stream".to_string())?
        .map_err(text)?
        .demuxed()
        .map_err(text)?;

    let mut described = false;
    loop {
        let item = timeout(STALL, frames.next())
            .await
            .map_err(|_| "the stream stalled".to_string())?
            .ok_or("the camera ended the stream")?
            .map_err(text)?;
        let CodecItem::VideoFrame(frame) = item else {
            continue;
        };
        if (!described || frame.has_new_parameters())
            && let Some(ParametersRef::Video(p)) = frames.streams()[video].parameters()
        {
            let (width, height) = p.pixel_dimensions();
            on_event(Event::Format {
                avcc: p.extra_data(),
                width,
                height,
            });
            described = true;
        }
        on_event(Event::Frame {
            data: frame.data(),
            keyframe: frame.is_random_access_point(),
            timestamp: frame.timestamp().elapsed(),
        });
    }
}
