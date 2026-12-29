use thiserror::Error;

/// Unified error type returned by `sanjevibe-core` operations.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("network error: {0}")]
    Network(reqwest::Error),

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

impl From<reqwest::Error> for CoreError {
    fn from(err: reqwest::Error) -> Self {
        Self::Network(err.without_url())
    }
}

pub type Result<T> = std::result::Result<T, CoreError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn network_error_strips_signed_query_urls() {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_millis(200))
            .build()
            .unwrap();
        let err = client
            .get("http://127.0.0.1:1/videoplayback?sig=SUPERSECRET&expire=999999")
            .send()
            .await
            .expect_err("unused port should fail");
        let core_err = CoreError::from(err);
        let msg = core_err.to_string();
        assert!(!msg.contains("SUPERSECRET"), "error leaked secret: {msg}");
        assert!(!msg.contains("videoplayback"), "error leaked url: {msg}");
    }
}
