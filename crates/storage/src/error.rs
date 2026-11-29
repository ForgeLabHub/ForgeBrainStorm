//! Storage-specific error types.
//!
//! All database operations return [`StorageResult`] which is an alias for
//! `Result<T, StorageError>`.

use thiserror::Error;

/// Storage error types.
#[derive(Debug, Error)]
pub enum StorageError {
    /// Database connection error.
    #[error("database connection error: {0}")]
    ConnectionError(String),

    /// Query execution error.
    #[error("query execution error: {0}")]
    QueryError(String),

    /// Record not found.
    #[error("record not found: {0}")]
    NotFound(String),

    /// Unique constraint violation.
    #[error("unique constraint violation: {0}")]
    UniqueViolation(String),

    /// Foreign key constraint violation.
    #[error("foreign key constraint violation: {0}")]
    ForeignKeyViolation(String),

    /// Check constraint violation.
    #[error("check constraint violation: {0}")]
    CheckViolation(String),

    /// Serialization/deserialization error.
    #[error("serialization error: {0}")]
    SerializationError(String),

    /// Migration error.
    #[error("migration error: {0}")]
    MigrationError(String),

    /// Transaction error.
    #[error("transaction error: {0}")]
    TransactionError(String),

    /// Pool error.
    #[error("connection pool error: {0}")]
    PoolError(String),

    /// Generic internal error.
    #[error("internal storage error: {0}")]
    Internal(String),
}

/// Result type for storage operations.
pub type StorageResult<T> = Result<T, StorageError>;

impl From<sqlx::Error> for StorageError {
    fn from(err: sqlx::Error) -> Self {
        match err {
            sqlx::Error::RowNotFound => StorageError::NotFound("record not found".to_string()),
            sqlx::Error::Database(db_err) => {
                if let Some(code) = db_err.code() {
                    match code.as_ref() {
                        "23505" => StorageError::UniqueViolation(db_err.message().to_string()),
                        "23503" => StorageError::ForeignKeyViolation(db_err.message().to_string()),
                        "23514" => StorageError::CheckViolation(db_err.message().to_string()),
                        _ => StorageError::QueryError(db_err.message().to_string()),
                    }
                } else {
                    StorageError::QueryError(db_err.message().to_string())
                }
            }
            sqlx::Error::PoolTimedOut => {
                StorageError::PoolError("connection pool timeout".to_string())
            }
            sqlx::Error::PoolClosed => {
                StorageError::PoolError("connection pool closed".to_string())
            }
            _ => StorageError::Internal(err.to_string()),
        }
    }
}

impl From<serde_json::Error> for StorageError {
    fn from(err: serde_json::Error) -> Self {
        StorageError::SerializationError(err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_display() {
        let err = StorageError::NotFound("user 42".to_string());
        assert_eq!(err.to_string(), "record not found: user 42");
    }

    #[test]
    fn test_sqlx_error_conversion() {
        let sqlx_err = sqlx::Error::RowNotFound;
        let storage_err: StorageError = sqlx_err.into();
        assert!(matches!(storage_err, StorageError::NotFound(_)));
    }
}
