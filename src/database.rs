use std::time::Duration;

use sqlx::{PgPool, Postgres, Transaction, postgres::PgPoolOptions};

const INITIAL_MIGRATION: &str = include_str!("../migrations/0001_postgres_sessions.sql");
const PLAYER_MIGRATION: &str = include_str!("../migrations/0002_player_profiles.sql");
const GAME_STATS_MIGRATION: &str = include_str!("../migrations/0003_game_results_and_stats.sql");
const WALLET_MIGRATION: &str = include_str!("../migrations/0004_earned_currency_wallet.sql");
const ACHIEVEMENTS_MIGRATION: &str = include_str!("../migrations/0005_player_achievements.sql");
const ATLAS_MIGRATION: &str = include_str!("../migrations/0006_player_atlas.sql");
const GUILD_COMMAND_MIGRATION: &str = include_str!("../migrations/0007_guild_command_settings.sql");
const USER_CONSENT_MIGRATION: &str = include_str!("../migrations/0008_user_consents.sql");
const WAYFARER_MIGRATION: &str = include_str!("../migrations/0009_wayfarer_rivalry.sql");
const CHRONICLE_MIGRATION: &str = include_str!("../migrations/0010_player_chronicle.sql");
const EXPEDITION_MIGRATION: &str = include_str!("../migrations/0011_expeditions.sql");
const INVENTORY_MIGRATION: &str = include_str!("../migrations/0012_player_inventory.sql");
const CRAFTING_MIGRATION: &str = include_str!("../migrations/0013_atlas_crafting_materials.sql");
const VAULT_MIGRATION: &str = include_str!("../migrations/0014_mosslight_resonance_vault.sql");
const VAULT_CHRONICLE_MIGRATION: &str =
    include_str!("../migrations/0015_mosslight_resonance_chronicle.sql");
const GUILD_PROJECT_MIGRATION: &str = include_str!("../migrations/0016_guild_projects.sql");
const WAYFARER_ACTIVITY_MIGRATION: &str =
    include_str!("../migrations/0017_wayfarer_cross_system_activities.sql");
const GLASSWATER_EXPEDITION_MIGRATION: &str =
    include_str!("../migrations/0018_glasswater_expedition_route.sql");

/// Serialize a player's writes with account deletion. Acquire before domain row locks.
pub(crate) async fn lock_player(
    transaction: &mut Transaction<'_, Postgres>,
    player_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('moonbyte:user:' || $1, 0))")
        .bind(player_id)
        .execute(&mut **transaction)
        .await?;
    Ok(())
}


/// Verify that a player profile still exists inside the caller's transaction.
pub(crate) async fn require_player(
    transaction: &mut Transaction<'_, Postgres>,
    player_id: &str,
) -> Result<(), sqlx::Error> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM player_profiles WHERE discord_user_id = $1)",
    )
    .bind(player_id)
    .fetch_one(&mut **transaction)
    .await?;
    if exists {
        Ok(())
    } else {
        Err(sqlx::Error::RowNotFound)
    }
}

/// Serialize a player-owned mutation with deletion, then reject stale commands.
pub(crate) async fn lock_existing_player(
    transaction: &mut Transaction<'_, Postgres>,
    player_id: &str,
) -> Result<(), sqlx::Error> {
    lock_player(transaction, player_id).await?;
    require_player(transaction, player_id).await
}

#[cfg(test)]
pub(crate) async fn wait_for_player_lock_waiters(
    pool: &PgPool,
    lock_key: i64,
    expected_waiters: i64,
) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let waiters: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_locks
                 WHERE locktype = 'advisory' AND NOT granted
                   AND classid = (($1::bigint >> 32) & 4294967295)::oid
                   AND objid = ($1::bigint & 4294967295)::oid
                   AND objsubid = 1",
            )
            .bind(lock_key)
            .fetch_one(pool)
            .await
            .expect("inspect advisory lock waiters");
            if waiters >= expected_waiters {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("player advisory-lock waiters should reach the expected count");
}

/// PostgreSQL connection pool and ordered schema migrations.
#[derive(Clone)]
pub struct Database {
    pool: PgPool,
}

impl Database {
    pub async fn connect(database_url: &str) -> Result<Self, sqlx::Error> {
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .acquire_timeout(Duration::from_secs(10))
            .connect(database_url)
            .await?;

        let database = Self { pool };
        database.migrate().await?;
        Ok(database)
    }

    pub fn pool(&self) -> PgPool {
        self.pool.clone()
    }

    /// Check database connectivity without exposing connection details.
    pub async fn health_check(&self) -> Result<(), sqlx::Error> {
        let _: i32 = sqlx::query_scalar("SELECT 1").fetch_one(&self.pool).await?;
        Ok(())
    }

    /// Read the authoritative UTC calendar date for published Almanac windows.
    pub async fn current_utc_date(&self) -> Result<String, sqlx::Error> {
        sqlx::query_scalar("SELECT to_char((now() AT TIME ZONE 'UTC')::date, 'YYYY-MM-DD')")
            .fetch_one(&self.pool)
            .await
    }

    /// Remove sessions whose inactivity window has elapsed.
    pub async fn remove_expired_sessions(&self) -> Result<u64, sqlx::Error> {
        let result = sqlx::query("DELETE FROM game_sessions WHERE expires_at <= now()")
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected())
    }

    async fn migrate(&self) -> Result<(), sqlx::Error> {
        let mut transaction = self.pool.begin().await?;

        // Serialise startup migrations when multiple bot processes start together.
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(0x4d4f_4f4e_4259_5445_i64)
            .execute(&mut *transaction)
            .await?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS moonbyte_schema_migrations (
                version BIGINT PRIMARY KEY,
                applied_at TIMESTAMPTZ NOT NULL DEFAULT now()
            )",
        )
        .execute(&mut *transaction)
        .await?;

        for (version, migration) in [
            (1_i64, INITIAL_MIGRATION),
            (2_i64, PLAYER_MIGRATION),
            (3_i64, GAME_STATS_MIGRATION),
            (4_i64, WALLET_MIGRATION),
            (5_i64, ACHIEVEMENTS_MIGRATION),
            (6_i64, ATLAS_MIGRATION),
            (7_i64, GUILD_COMMAND_MIGRATION),
            (8_i64, USER_CONSENT_MIGRATION),
            (9_i64, WAYFARER_MIGRATION),
            (10_i64, CHRONICLE_MIGRATION),
            (11_i64, EXPEDITION_MIGRATION),
            (12_i64, INVENTORY_MIGRATION),
            (13_i64, CRAFTING_MIGRATION),
            (14_i64, VAULT_MIGRATION),
            (15_i64, VAULT_CHRONICLE_MIGRATION),
            (16_i64, GUILD_PROJECT_MIGRATION),
            (17_i64, WAYFARER_ACTIVITY_MIGRATION),
            (18_i64, GLASSWATER_EXPEDITION_MIGRATION),
        ] {
            let already_applied: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM moonbyte_schema_migrations WHERE version = $1)",
            )
            .bind(version)
            .fetch_one(&mut *transaction)
            .await?;

            if already_applied {
                continue;
            }

            for statement in migration
                .split(';')
                .map(str::trim)
                .filter(|sql| !sql.is_empty())
            {
                sqlx::query(statement).execute(&mut *transaction).await?;
            }

            sqlx::query("INSERT INTO moonbyte_schema_migrations (version) VALUES ($1)")
                .bind(version)
                .execute(&mut *transaction)
                .await?;
        }

        transaction.commit().await
    }
}
