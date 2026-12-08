/// Errors from walking sources and ingesting events.
#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    #[error("catalog: {0}")]
    Catalog(#[from] tachyon_catalog::Error),
    #[error("walk {location}: {message}")]
    Walk { location: String, message: String },
    #[error("bad event payload: {0}")]
    Decode(#[from] serde_json::Error),
    #[error("unknown source: {0}")]
    UnknownSource(String),
    #[error("bad source config: {0}")]
    Config(String),
}

impl IngestError {
    pub(crate) fn walk(location: impl Into<String>, message: impl ToString) -> Self {
        Self::Walk { location: location.into(), message: message.to_string() }
    }
}

pub type Result<T> = std::result::Result<T, IngestError>;
