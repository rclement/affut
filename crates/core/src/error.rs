#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("camera unreachable: {0}")]
    Unreachable(String),
    #[error("camera answered HTTP {0}")]
    Http(u16),
    #[error("camera refused command {cmd} (status {status})")]
    Rejected { cmd: u32, status: i64 },
    #[error("unexpected reply to command {cmd}: {reason}")]
    Unparsed { cmd: u32, reason: String },
    #[error("{0}")]
    Invalid(String),
    #[error("this camera does not support {0}")]
    Unsupported(&'static str),
    #[error("command {0} is blocked: {1}")]
    Blocked(u32, &'static str),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;
