use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgSslMode};

use crate::error::{DbError, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SslConfig {
    Disable,
    VerifyPeer { ca_cert_file: PathBuf },
    NoVerify,
}

#[derive(Clone, Debug)]
pub struct DbConfig {
    pub database_url: Option<String>,
    pub user: String,
    pub pass: String,
    pub host: String,
    pub port: u16,
    pub name: String,
    pub socket_dir: Option<PathBuf>,
    pub pool_size: u32,
    pub timeout_ms: u64,
    pub idle_timeout_secs: u64,
    pub ssl: SslConfig,
}

impl Default for DbConfig {
    fn default() -> Self {
        Self {
            database_url: None,
            user: "postgres".to_owned(),
            pass: "postgres".to_owned(),
            host: "localhost".to_owned(),
            port: 5432,
            name: "teslamate".to_owned(),
            socket_dir: None,
            pool_size: 3,
            timeout_ms: 60_000,
            idle_timeout_secs: 180,
            ssl: SslConfig::Disable,
        }
    }
}

pub fn build_connect_options(cfg: &DbConfig) -> Result<PgConnectOptions> {
    let mut opts = if let Some(ref url) = cfg.database_url {
        PgConnectOptions::from_str(url).map_err(|e| DbError::Config(e.to_string()))?
    } else {
        let mut base = PgConnectOptions::new_without_pgpass()
            .username(&cfg.user)
            .password(&cfg.pass)
            .database(&cfg.name)
            .port(cfg.port);

        if let Some(ref socket_dir) = cfg.socket_dir {
            base = base.socket(socket_dir);
        } else {
            base = base.host(&cfg.host);
        }
        base
    };

    opts = match &cfg.ssl {
        SslConfig::Disable => {
            if cfg.database_url.is_some() {
                opts
            } else {
                opts.ssl_mode(PgSslMode::Disable)
            }
        }
        SslConfig::NoVerify => opts.ssl_mode(PgSslMode::Require),
        SslConfig::VerifyPeer { ca_cert_file } => opts
            .ssl_mode(PgSslMode::VerifyFull)
            .ssl_root_cert(ca_cert_file),
    };

    Ok(opts.statement_cache_capacity(64))
}

/// Creates a scale-to-zero PostgreSQL connection pool:
/// - `min_connections(0)` allows dropping to 0 active connections during vehicle sleep
/// - `max_connections(pool_size)` defaults to 3
/// - `idle_timeout(180s)` releases idle connections promptly
pub async fn create_pool(cfg: &DbConfig) -> Result<PgPool> {
    let opts = build_connect_options(cfg)?;
    let pool = PgPoolOptions::new()
        .min_connections(0)
        .max_connections(cfg.pool_size.max(1))
        .idle_timeout(Some(Duration::from_secs(cfg.idle_timeout_secs)))
        .acquire_timeout(Duration::from_millis(cfg.timeout_ms))
        .test_before_acquire(false)
        .connect_with(opts)
        .await?;
    Ok(pool)
}
