//! One error type for everything the AI features can run into.

#[derive(Debug, thiserror::Error)]
pub enum AiError {
    /// The kill switch is on, or nothing is configured.
    #[error("AI features are turned off")]
    Off,
    #[error("AI is not set up: {0}")]
    NotConfigured(String),
    #[error("the {0} feature is turned off")]
    FeatureOff(&'static str),
    #[error("the monthly budget for {0} is used up")]
    Budget(&'static str),
    #[error("the monthly spending cap of ${0:.2} is used up")]
    SpendCap(f64),
    #[error("the provider answered {status}: {message}")]
    Http { status: u16, message: String },
    #[error("the provider did not answer in time")]
    Timeout,
    #[error("could not reach the provider: {0}")]
    Transport(String),
    /// The model's answer could not be used (not JSON, wrong shape, wrong counts).
    #[error("unusable answer from the model: {0}")]
    Invalid(String),
    #[error("{0}")]
    Other(String),
    #[error("database error")]
    Db(#[from] sqlx::Error),
}

pub type Result<T> = std::result::Result<T, AiError>;

impl AiError {
    /// Nothing will work until a setting or the month changes: a pass should stop, not go on.
    pub fn is_stop(&self) -> bool {
        matches!(
            self,
            AiError::Off
                | AiError::NotConfigured(_)
                | AiError::FeatureOff(_)
                | AiError::Budget(_)
                | AiError::SpendCap(_)
        )
    }

    /// The provider or network failed for now; asking again later may work.
    pub fn is_transient(&self) -> bool {
        match self {
            AiError::Http { status, .. } => *status == 429 || *status >= 500,
            AiError::Timeout | AiError::Transport(_) => true,
            _ => false,
        }
    }

    /// Worth asking again (a different sample may fix it).
    pub fn is_invalid(&self) -> bool {
        matches!(self, AiError::Invalid(_))
    }
}
