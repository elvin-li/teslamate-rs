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
            pool_size: 6,
            timeout_ms: 30_000,
            idle_timeout_secs: 180,
            ssl: SslConfig::Disable,
        }
    }
}

/// Workload-isolated PostgreSQL pool pair:
/// - `write`: reserved for real-time vehicle actors (`PositionBatcher`, `close_drive`, OAuth token persistence)
/// - `analytics`: bounded scale-to-zero pool dedicated to read-only Grafana dashboards & multi-year footprint queries
///   so heavy analytical queries can never starve real-time vehicle telemetry writes.
#[derive(Clone, Debug)]
pub struct DbPools {
    pub write: PgPool,
    pub analytics: PgPool,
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

    Ok(opts.statement_cache_capacity(96))
}

/// Creates a scale-to-zero PostgreSQL connection pool:
/// - `min_connections(0)` allows dropping to 0 active connections during vehicle sleep (0 idle I/O)
/// - `max_connections(pool_size)` defaults to 6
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

/// Creates a dedicated scale-to-zero analytics pool (`max_connections` bounded to `2..=4`)
/// so concurrent Grafana panels or footprint scans never block real-time vehicle telemetry writes.
pub async fn create_analytics_pool(cfg: &DbConfig) -> Result<PgPool> {
    let opts = build_connect_options(cfg)?;
    let analytics_max = (cfg.pool_size / 2).clamp(2, 4);
    let pool = PgPoolOptions::new()
        .min_connections(0)
        .max_connections(analytics_max)
        .idle_timeout(Some(Duration::from_secs(120)))
        .acquire_timeout(Duration::from_millis(cfg.timeout_ms.min(25_000)))
        .test_before_acquire(false)
        .connect_with(opts)
        .await?;
    Ok(pool)
}

pub async fn create_isolated_pools(cfg: &DbConfig) -> Result<DbPools> {
    let (write, analytics) = tokio::try_join!(create_pool(cfg), create_analytics_pool(cfg))?;
    Ok(DbPools { write, analytics })
}
