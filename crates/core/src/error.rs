use std::path::PathBuf;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not read {}: {reason}", path.display())]
    Decode { path: PathBuf, reason: String },
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("library database: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("speech model: {0}")]
    Model(String),
    #[error("network: {0}")]
    Network(String),
    #[error("audio device: {0}")]
    Device(String),
    #[error("{0}")]
    Invalid(String),
    #[error("cancelled")]
    Cancelled,
}
