use thiserror::Error;

/// Unified error type returned by `sanjevibe-core` operations.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),

    #[error("http error {status}: {message}")]
    Http { status: u16, message: String },

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("url parse error: {0}")]
    Url(#[from] url::ParseError),

    #[error("audio decode error: {0}")]
    Decode(String),

    #[error("audio output error: {0}")]
    AudioOutput(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("invalid state: {0}")]
    InvalidState(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;
