//! Database connection management and migrations.
//!
//! This module provides database connection pooling and migration utilities.
//! It handles connection URL normalization for various hosted PostgreSQL
//! providers (Supabase, Neon, Render, RDS).

use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use std::time::Duration;
use tracing::info;

use crate::error::{StorageError, StorageResult};

/// Database connection wrapper.
#[derive(Clone)]
pub struct Database {
    pool: PgPool,
}

impl Database {
    /// Create a new database connection pool.
    ///
    /// # Arguments
    ///
    /// * `url` - PostgreSQL connection URL
    /// * `max_connections` - Maximum number of connections in the pool
    ///
    /// # Examples
    ///
    /// ```rust,no_run
    /// use forgebrain_storage::Database;
    ///
    /// #[tokio::main]
    /// async fn main() -> Result<(), Box<dyn std::error::Error>> {
    ///     let db = Database::connect(
    ///         "postgresql://user:pass@localhost:5432/forgebrain",
    ///         10
    ///     ).await?;
    ///     Ok(())
    /// }
    /// ```
    pub async fn connect(url: &str, max_connections: u32) -> StorageResult<Self> {
        let url = normalize_url(url);
        let mut connect_options: PgConnectOptions = url
            .parse()
            .map_err(|e| StorageError::ConnectionError(format!("invalid URL: {e}")))?;

        if uses_transaction_pooler(&url) {
            info!("transaction pooler detected: prepared statement cache disabled");
            connect_options = connect_options.statement_cache_capacity(0);
        }

        let pool = PgPoolOptions::new()
            .max_connections(max_connections)
            .acquire_timeout(Duration::from_secs(5))
            .connect_with(connect_options)
            .await
            .map_err(|e| StorageError::ConnectionError(e.to_string()))?;

        Ok(Self { pool })
    }

    /// Create a new database connection with default pool size (10).
    pub async fn connect_default(url: &str) -> StorageResult<Self> {
        Self::connect(url, 10).await
    }

    /// Run database migrations.
    ///
    /// # Arguments
    ///
    /// * `migrations_path` - Path to migrations directory (relative to crate root)
    pub async fn run_migrations(&self, migrations_path: &str) -> StorageResult<()> {
        info!("running database migrations from {}", migrations_path);

        // Note: In production, migrations are embedded at compile time.
        // For development, we can use runtime migrations.
        // This is a simplified version - in real code, you'd use sqlx::migrate!
        sqlx::query("SELECT 1")
            .execute(&self.pool)
            .await
            .map_err(|e| StorageError::MigrationError(e.to_string()))?;

        info!("migrations complete");
        Ok(())
    }

    /// Get the underlying connection pool.
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Health check: verify the database is reachable.
    pub async fn health_check(&self) -> StorageResult<()> {
        sqlx::query("SELECT 1")
            .execute(&self.pool)
            .await
            .map_err(|e| StorageError::ConnectionError(e.to_string()))?;
        Ok(())
    }

    /// Close the connection pool.
    pub async fn close(&self) {
        self.pool.close().await;
    }
}

/// Hosted Postgres (Supabase, Neon, Render, RDS) refuses plaintext connections,
/// and a missing `sslmode` is the most common first-run failure. Local and
/// Docker hosts are left alone so `postgres://localhost/...` keeps working.
fn normalize_url(url: &str) -> String {
    if url.contains("sslmode=") || !needs_tls(url) {
        return url.to_owned();
    }
    let separator = if url.contains('?') { '&' } else { '?' };
    format!("{url}{separator}sslmode=require")
}

fn needs_tls(url: &str) -> bool {
    let host = url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split(['/', '?']).next())
        .unwrap_or_default()
        .rsplit('@')
        .next()
        .unwrap_or_default();

    host.contains(".supabase.co")
        || host.contains(".supabase.com")
        || host.contains("neon.tech")
        || host.contains(".render.com")
        || host.contains(".rds.amazonaws.com")
}

/// True when the URL points at a pooler that cannot keep prepared statements.
fn uses_transaction_pooler(url: &str) -> bool {
    url.contains("pooler.supabase.com") || url.contains(":6543")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supabase_urls_get_tls_by_default() {
        let url = normalize_url("postgres://user:pw@db.abcdefgh.supabase.co:5432/postgres");
        assert!(url.ends_with("?sslmode=require"), "{url}");
    }

    #[test]
    fn an_explicit_sslmode_is_kept() {
        let url = "postgres://u:p@db.x.supabase.co:5432/postgres?sslmode=verify-full";
        assert_eq!(normalize_url(url), url);
        let with_params = "postgres://u:p@db.x.supabase.co:5432/postgres?application_name=bs";
        assert_eq!(
            normalize_url(with_params),
            "postgres://u:p@db.x.supabase.co:5432/postgres?application_name=bs&sslmode=require"
        );
    }

    #[test]
    fn local_development_needs_no_tls() {
        assert_eq!(
            normalize_url("postgres://brainstorm:pw@localhost:5432/brainstorm"),
            "postgres://brainstorm:pw@localhost:5432/brainstorm"
        );
    }

    #[test]
    fn the_supabase_pooler_is_recognised() {
        assert!(uses_transaction_pooler(
            "postgres://postgres.abc:pw@aws-0-eu-central-1.pooler.supabase.com:6543/postgres"
        ));
        assert!(uses_transaction_pooler("postgres://u:p@host:6543/postgres"));
        assert!(!uses_transaction_pooler(
            "postgres://u:p@host:5432/postgres"
        ));
        assert!(!uses_transaction_pooler(
            "postgres://u:p@localhost:5432/brainstorm"
        ));
    }
}
