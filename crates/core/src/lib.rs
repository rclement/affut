//! Local-network client for WiFi access-point trail / bird-feeder cameras.
//!
//! No cloud, no account: every request goes to the camera itself.

mod camera;
mod error;
mod files;
mod heartbeat;
pub mod protocol;
mod transport;
pub mod types;
mod xml;

pub use camera::{Camera, Confirmed, Options, Sink};
pub use error::{Error, Result};
pub use files::{MediaStream, device_path_to_url_path};
pub use heartbeat::Heartbeat;
pub use transport::Exchange;
