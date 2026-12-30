//! Local-network client for WiFi access-point trail / bird-feeder cameras.
//!
//! No cloud, no account: every request goes to the camera itself.
//!
//! Applications use the [`Camera`] trait and pick a model from [`models`].
//! Each wire protocol lives in its own module under [`protocols`].

mod camera;
pub mod download;
mod error;
mod heartbeat;
pub mod models;
pub mod protocols;
mod transport;
pub mod types;

pub use camera::{Camera, Confirmed, MediaStream, Options, Sink};
pub use error::{Error, Result};
pub use heartbeat::{Heartbeat, start_heartbeat};
pub use transport::Exchange;
