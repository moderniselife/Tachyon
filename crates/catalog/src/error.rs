/// Errors from catalog operations.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),
    #[error("migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("not found: {0}")]
    NotFound(&'static str),
    #[error("{0}")]
    Conflict(&'static str),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A deadlock or serialization failure: the transaction lost a race and can simply run again.
pub fn is_contention(e: &sqlx::Error) -> bool {
    matches!(
        e.as_database_error().and_then(|d| d.code()).as_deref(),
        Some("40P01" | "40001")
    )
}
