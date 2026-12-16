use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sqlx(#[from] sqlx::Error),

    #[error("invalid database configuration: {0}")]
    Config(String),

    #[error("migration {version} ({name}) failed: {source}")]
    Migration {
        version: i64,
        name: String,
        #[source]
        source: sqlx::Error,
    },

    #[error("drive {0} not found")]
    DriveNotFound(i32),

    #[error("charging process {0} not found")]
    ChargingProcessNotFound(i32),
}

pub type Result<T> = std::result::Result<T, DbError>;
