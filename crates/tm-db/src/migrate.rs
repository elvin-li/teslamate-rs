use std::collections::HashSet;

use sqlx::{Acquire, PgPool};
use tracing::{debug, info};

use crate::error::{DbError, Result};

include!(concat!(env!("OUT_DIR"), "/ecto_migrations.rs"));

const MIGRATION_LOCK_ID: i64 = 0x544D_5253_4D49_4752_i64;

/// Runs embedded Ecto-compatible SQL migrations using `public.schema_migrations`
/// (`version BIGINT PRIMARY KEY, inserted_at TIMESTAMP(0) WITHOUT TIME ZONE`).
/// Never creates `_sqlx_migrations` so users can switch back to official TeslaMate at any time.
pub async fn run_migrations(pool: &PgPool) -> Result<usize> {
    let mut lock_conn = pool.acquire().await?;
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(MIGRATION_LOCK_ID)
        .execute(&mut *lock_conn)
        .await?;

    let mig_res: Result<usize> = async {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS public.schema_migrations (
                version bigint PRIMARY KEY,
                inserted_at timestamp(0) without time zone
            )",
        )
        .execute(&mut *lock_conn)
        .await?;

        let applied_rows: Vec<(i64,)> =
            sqlx::query_as("SELECT version FROM public.schema_migrations ORDER BY version ASC")
                .fetch_all(&mut *lock_conn)
                .await?;
        let applied: HashSet<i64> = applied_rows.into_iter().map(|(v,)| v).collect();

        let mut newly_applied = 0usize;
        for &(version, name, sql) in MIGRATIONS {
            if applied.contains(&version) {
                continue;
            }

            debug!(version, name, "applying ecto migration");
            let mut tx = lock_conn.begin().await?;

            sqlx::raw_sql(sql)
                .execute(&mut *tx)
                .await
                .map_err(|source| DbError::Migration {
                    version,
                    name: name.to_owned(),
                    source,
                })?;

            sqlx::query(
                "INSERT INTO public.schema_migrations (version, inserted_at)
                 VALUES ($1, NOW() AT TIME ZONE 'UTC')
                 ON CONFLICT (version) DO NOTHING",
            )
            .bind(version)
            .execute(&mut *tx)
            .await
            .map_err(|source| DbError::Migration {
                version,
                name: name.to_owned(),
                source,
            })?;

            tx.commit().await?;
            newly_applied += 1;
        }

        if newly_applied > 0 {
            info!(count = newly_applied, "applied ecto schema migrations");
        }
        Ok(newly_applied)
    }
    .await;

    let unlock_res = sqlx::query("SELECT pg_advisory_unlock($1)")
        .bind(MIGRATION_LOCK_ID)
        .execute(&mut *lock_conn)
        .await;
    let newly_applied = mig_res?;
    unlock_res?;
    Ok(newly_applied)
}

pub fn embedded_migration_versions() -> Vec<i64> {
    MIGRATIONS.iter().map(|(v, _, _)| *v).collect()
}
