use std::fmt;

use sqlx::{PgPool, Postgres, Transaction};

use super::{
    engine::{GameAction, GameError},
    model::{GameKind, GamePhase, GameSession, SessionSnapshot},
};

/// Database-backed session operations. Each mutation is committed atomically
/// before the Discord adapter sends a response.
#[derive(Clone)]
pub struct GameRuntime {
    pool: PgPool,
}

#[derive(Debug)]
pub enum GameRuntimeError {
    Domain(GameError),
    Database(sqlx::Error),
    Serialization(serde_json::Error),
    UnsupportedStateVersion(i16),
    StaleAction,
    PlayerNotReady,
}

impl fmt::Display for GameRuntimeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Domain(error) => fmt::Display::fmt(error, formatter),
            Self::Database(_) => formatter.write_str("The game store is temporarily unavailable."),
            Self::Serialization(_) => {
                formatter.write_str("The stored game state could not be read.")
            }
            Self::UnsupportedStateVersion(version) => {
                write!(
                    formatter,
                    "Stored game state version {version} is not supported."
                )
            }
            Self::StaleAction => {
                formatter.write_str("That game board is out of date. Refresh it before moving.")
            }
            Self::PlayerNotReady => {
                formatter.write_str("Your player profile or current policy acceptance is no longer available. Review the current Terms and Privacy Policy before starting or continuing a game.")
            }
        }
    }
}

impl std::error::Error for GameRuntimeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Domain(error) => Some(error),
            Self::Database(error) => Some(error),
            Self::Serialization(error) => Some(error),
            Self::UnsupportedStateVersion(_) | Self::StaleAction | Self::PlayerNotReady => None,
        }
    }
}

impl From<GameError> for GameRuntimeError {
    fn from(error: GameError) -> Self {
        Self::Domain(error)
    }
}
impl From<sqlx::Error> for GameRuntimeError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}
impl From<serde_json::Error> for GameRuntimeError {
    fn from(error: serde_json::Error) -> Self {
        Self::Serialization(error)
    }
}

impl GameRuntime {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn start(
        &self,
        game: GameKind,
        player_id: &str,
        guild_id: Option<&str>,
    ) -> Result<SessionSnapshot, GameRuntimeError> {
        if game.requires_opponent() && guild_id.is_none() {
            return Err(GameError::WrongGuild.into());
        }

        #[cfg(test)]
        crate::profile::create_test_player(self.pool.clone(), player_id, "Game Tester")
            .await
            .expect("register an explicitly-consented game test player");

        let mut transaction = self.pool.begin().await?;
        crate::database::lock_player(&mut transaction, player_id).await?;
        require_current_player(&mut transaction, player_id).await?;
        ensure_active_session_capacity(&mut transaction, player_id, guild_id).await?;
        let sequence: i64 = sqlx::query_scalar("SELECT nextval('moonbyte_session_id_seq')")
            .fetch_one(&mut *transaction)
            .await?;
        let id = format!("MB-{sequence:06}");
        let session =
            GameSession::create(id, game, player_id.to_owned(), guild_id.map(str::to_owned));
        let snapshot = session.snapshot();
        let state_json = serde_json::to_string(&session)?;

        sqlx::query(
            "INSERT INTO game_sessions              (session_id, game_id, guild_id, phase, state_version, action_count, session_state, expires_at)              VALUES ($1, $2, $3, $4, 1, 0, $5::jsonb, now() + interval '24 hours')",
        )
        .bind(&snapshot.id)
        .bind(snapshot.game.definition().id)
        .bind(snapshot.guild_id.as_deref())
        .bind(snapshot.phase.to_string())
        .bind(state_json)
        .execute(&mut *transaction)
        .await?;

        transaction.commit().await?;
        Ok(snapshot)
    }

    pub async fn join(
        &self,
        session_id: &str,
        player_id: &str,
        guild_id: Option<&str>,
    ) -> Result<SessionSnapshot, GameRuntimeError> {
        #[cfg(test)]
        crate::profile::create_test_player(self.pool.clone(), player_id, "Game Tester")
            .await
            .expect("register an explicitly-consented joining test player");

        let mut transaction = self.pool.begin().await?;
        crate::database::lock_player(&mut transaction, player_id).await?;
        require_current_player(&mut transaction, player_id).await?;
        let mut session = load_for_update(&mut transaction, session_id).await?;
        session.join(player_id, guild_id)?;
        ensure_active_session_capacity(&mut transaction, player_id, guild_id).await?;
        persist_locked(&mut transaction, &session).await?;
        transaction.commit().await?;
        Ok(session.snapshot())
    }

    pub async fn act(
        &self,
        session_id: &str,
        player_id: &str,
        guild_id: Option<&str>,
        input: &str,
    ) -> Result<SessionSnapshot, GameRuntimeError> {
        self.act_with_version(session_id, player_id, guild_id, input, None)
            .await
    }

    /// Apply an interaction only if its displayed board version is still current.
    /// The comparison runs after the row lock is acquired, closing the race
    /// between the Discord preflight read and concurrent component deliveries.
    pub async fn act_at_version(
        &self,
        session_id: &str,
        player_id: &str,
        guild_id: Option<&str>,
        input: &str,
        expected_action_count: u32,
    ) -> Result<SessionSnapshot, GameRuntimeError> {
        self.act_with_version(
            session_id,
            player_id,
            guild_id,
            input,
            Some(expected_action_count),
        )
        .await
    }

    async fn act_with_version(
        &self,
        session_id: &str,
        player_id: &str,
        guild_id: Option<&str>,
        input: &str,
        expected_action_count: Option<u32>,
    ) -> Result<SessionSnapshot, GameRuntimeError> {
        let mut transaction = self.pool.begin().await?;
        // Read participants without locking the session, then acquire all per-player
        // deletion locks in stable order before taking the session row. This matches
        // account deletion's lock order and prevents writes into deleted profiles.
        let players_json: Option<String> = sqlx::query_scalar(
            "SELECT (session_state -> 'players')::text FROM game_sessions \
             WHERE session_id = $1 AND expires_at > now()",
        )
        .bind(normalise_session_id(session_id))
        .fetch_optional(&mut *transaction)
        .await?;
        let players_json = players_json.ok_or(GameError::NotJoinable)?;
        let mut locked_player_ids: Vec<String> = serde_json::from_str(&players_json)?;
        locked_player_ids.sort();
        locked_player_ids.dedup();
        if locked_player_ids.is_empty() {
            return Err(GameError::NotJoinable.into());
        }
        for id in &locked_player_ids {
            crate::database::lock_player(&mut transaction, id).await?;
            require_current_player(&mut transaction, id).await?;
        }

        let mut session = load_for_update(&mut transaction, session_id).await?;
        let mut current_player_ids = session.snapshot().players;
        current_player_ids.sort();
        current_player_ids.dedup();
        if current_player_ids != locked_player_ids {
            return Err(GameRuntimeError::StaleAction);
        }
        if session.guild_id() != guild_id {
            return Err(GameError::WrongGuild.into());
        }
        if expected_action_count.is_some_and(|expected| session.snapshot().action_count != expected)
        {
            return Err(GameRuntimeError::StaleAction);
        }
        let action = GameAction::parse(session.game(), input)?;
        session.act(player_id, action)?;
        persist_locked(&mut transaction, &session).await?;
        transaction.commit().await?;
        Ok(session.snapshot())
    }

    pub async fn get(
        &self,
        session_id: &str,
        player_id: &str,
        guild_id: Option<&str>,
    ) -> Result<SessionSnapshot, GameRuntimeError> {
        let stored: Option<(i16, String)> = sqlx::query_as(
            "SELECT state_version, session_state::text FROM game_sessions \
             WHERE session_id = $1 AND expires_at > now()",
        )
        .bind(normalise_session_id(session_id))
        .fetch_optional(&self.pool)
        .await?;

        let (version, state_json) = stored.ok_or(GameError::NotJoinable)?;
        let session = decode_session(version, &state_json)?;
        if !session.is_visible_to(player_id, guild_id) {
            return Err(GameError::NotParticipant.into());
        }
        Ok(session.snapshot())
    }

    /// List the requester's non-expired sessions in the current guild or DM scope.
    /// The JSONB participant predicate is repeated by a domain-level visibility check.
    pub async fn list_active_for_player(
        &self,
        player_id: &str,
        guild_id: Option<&str>,
    ) -> Result<Vec<SessionSnapshot>, GameRuntimeError> {
        let stored: Vec<(i16, String)> = sqlx::query_as(
            "SELECT state_version, session_state::text FROM game_sessions \
             WHERE expires_at > now() \
               AND phase IN ('waiting for players', 'active') \
               AND guild_id IS NOT DISTINCT FROM $2 \
               AND (session_state -> 'players') @> jsonb_build_array($1::text) \
             ORDER BY updated_at DESC, session_id ASC \
             LIMIT 10",
        )
        .bind(player_id)
        .bind(guild_id)
        .fetch_all(&self.pool)
        .await?;

        let mut snapshots = Vec::with_capacity(stored.len());
        for (version, state_json) in stored {
            let session = decode_session(version, &state_json)?;
            if session.is_visible_to(player_id, guild_id) {
                snapshots.push(session.snapshot());
            }
        }
        Ok(snapshots)
    }

    pub async fn leave(
        &self,
        session_id: &str,
        player_id: &str,
        guild_id: Option<&str>,
    ) -> Result<SessionSnapshot, GameRuntimeError> {
        let mut transaction = self.pool.begin().await?;
        crate::database::lock_existing_player(&mut transaction, player_id)
            .await
            .map_err(|error| match error {
                sqlx::Error::RowNotFound => GameRuntimeError::PlayerNotReady,
                other => GameRuntimeError::Database(other),
            })?;
        let mut session = load_for_update(&mut transaction, session_id).await?;
        if session.guild_id() != guild_id {
            return Err(GameError::WrongGuild.into());
        }
        session.leave(player_id)?;
        persist_locked(&mut transaction, &session).await?;
        transaction.commit().await?;
        Ok(session.snapshot())
    }
}

async fn require_current_player(
    transaction: &mut Transaction<'_, Postgres>,
    player_id: &str,
) -> Result<(), GameRuntimeError> {
    let current_consent: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM user_consents
            WHERE discord_user_id = $1
              AND terms_version = $2
              AND privacy_version = $3
        )",
    )
    .bind(player_id)
    .bind(crate::consent::TERMS_VERSION)
    .bind(crate::consent::PRIVACY_VERSION)
    .fetch_one(&mut **transaction)
    .await?;
    let profile_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM player_profiles WHERE discord_user_id = $1
        )",
    )
    .bind(player_id)
    .fetch_one(&mut **transaction)
    .await?;
    if !current_consent || !profile_exists {
        return Err(GameRuntimeError::PlayerNotReady);
    }
    Ok(())
}

const MAX_ACTIVE_SESSIONS_PER_PLAYER: i64 = 10;

async fn ensure_active_session_capacity(
    transaction: &mut Transaction<'_, Postgres>,
    player_id: &str,
    guild_id: Option<&str>,
) -> Result<(), GameRuntimeError> {
    let active_sessions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_sessions \
         WHERE expires_at > now() \
           AND phase IN ('waiting for players', 'active') \
           AND guild_id IS NOT DISTINCT FROM $2 \
           AND (session_state -> 'players') @> jsonb_build_array($1::text)",
    )
    .bind(player_id)
    .bind(guild_id)
    .fetch_one(&mut **transaction)
    .await?;

    if active_sessions >= MAX_ACTIVE_SESSIONS_PER_PLAYER {
        return Err(GameError::SessionLimitReached.into());
    }
    Ok(())
}

async fn load_for_update(
    transaction: &mut Transaction<'_, Postgres>,
    session_id: &str,
) -> Result<GameSession, GameRuntimeError> {
    let stored: Option<(i16, String)> = sqlx::query_as(
        "SELECT state_version, session_state::text FROM game_sessions \
         WHERE session_id = $1 AND expires_at > now() FOR UPDATE",
    )
    .bind(normalise_session_id(session_id))
    .fetch_optional(&mut **transaction)
    .await?;

    let (version, state_json) = stored.ok_or(GameError::NotJoinable)?;
    decode_session(version, &state_json)
}

async fn persist_locked(
    transaction: &mut Transaction<'_, Postgres>,
    session: &GameSession,
) -> Result<(), GameRuntimeError> {
    let snapshot = session.snapshot();
    let state_json = serde_json::to_string(session)?;

    let result = sqlx::query(
        "UPDATE game_sessions \
         SET game_id = $2, guild_id = $3, phase = $4, action_count = $5, \
             session_state = $6::jsonb, updated_at = now(), \
             expires_at = now() + interval '24 hours' \
         WHERE session_id = $1 AND state_version = 1",
    )
    .bind(session.id())
    .bind(snapshot.game.definition().id)
    .bind(snapshot.guild_id.as_deref())
    .bind(snapshot.phase.to_string())
    .bind(i64::from(snapshot.action_count))
    .bind(state_json)
    .execute(&mut **transaction)
    .await?;

    if result.rows_affected() != 1 {
        return Err(GameError::NotJoinable.into());
    }

    // Persist a completed result and update each participant's aggregate stats
    // in the same transaction as the final game-state snapshot.
    if snapshot.phase == GamePhase::Completed {
        let winner = snapshot.winner.as_deref();
        let outcome = if winner.is_some() {
            "won"
        } else if snapshot.game.requires_opponent() {
            "draw"
        } else {
            "completed"
        };
        let player_ids = serde_json::to_string(&snapshot.players)?;
        let inserted = sqlx::query(
            "INSERT INTO game_results \
             (session_id, game_id, outcome, winner_player_id, player_ids, action_count) \
             VALUES ($1, $2, $3, $4, $5::jsonb, $6) \
             ON CONFLICT (session_id) DO NOTHING",
        )
        .bind(&snapshot.id)
        .bind(snapshot.game.definition().id)
        .bind(outcome)
        .bind(winner)
        .bind(player_ids)
        .bind(i64::from(snapshot.action_count))
        .execute(&mut **transaction)
        .await?
        .rows_affected()
            == 1;

        if inserted {
            for player_id in &snapshot.players {
                let games_won = if winner == Some(player_id.as_str()) {
                    1_i64
                } else {
                    0_i64
                };
                let draws = if outcome == "draw" { 1_i64 } else { 0_i64 };
                sqlx::query(
                    "INSERT INTO player_game_stats \
                     (discord_user_id, game_id, games_played, games_won, draws) \
                     VALUES ($1, $2, 1, $3, $4) \
                     ON CONFLICT (discord_user_id, game_id) DO UPDATE SET \
                         games_played = player_game_stats.games_played + 1, \
                         games_won = player_game_stats.games_won + EXCLUDED.games_won, \
                         draws = player_game_stats.draws + EXCLUDED.draws, \
                         updated_at = now()",
                )
                .bind(player_id)
                .bind(snapshot.game.definition().id)
                .bind(games_won)
                .bind(draws)
                .execute(&mut **transaction)
                .await?;

                crate::wallet::award_first_game_completion(
                    transaction,
                    player_id,
                    snapshot.game.definition().id,
                    &snapshot.id,
                )
                .await?;
                crate::achievement::award_for_player_completion(
                    transaction,
                    player_id,
                    &snapshot.id,
                )
                .await?;
                crate::wayfarer::record_game_completion(
                    transaction,
                    player_id,
                    snapshot.game.definition().id,
                    games_won == 1,
                )
                .await?;
            }

            crate::wayfarer::record_rivalry_match(transaction, &snapshot.players, winner).await?;
        }
    }
    Ok(())
}

fn decode_session(version: i16, state_json: &str) -> Result<GameSession, GameRuntimeError> {
    if version != 1 {
        return Err(GameRuntimeError::UnsupportedStateVersion(version));
    }
    Ok(serde_json::from_str(state_json)?)
}

fn normalise_session_id(id: &str) -> String {
    id.trim().to_ascii_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;

    async fn runtime() -> GameRuntime {
        let database_url = std::env::var("DATABASE_URL")
            .expect("PostgreSQL integration tests require DATABASE_URL");
        let database = Database::connect(&database_url)
            .await
            .expect("PostgreSQL must be available and migrations must apply");
        GameRuntime::new(database.pool())
    }

    #[tokio::test]
    async fn completed_games_write_results_and_stats_once() {
        let runtime = runtime().await;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let player_id = format!("stats-{nonce}");
        let session = runtime
            .start(GameKind::WordScramble, &player_id, None)
            .await
            .expect("start word scramble");
        let completed = runtime
            .act(&session.id, &player_id, None, "orbit")
            .await
            .expect("solve word scramble");
        assert_eq!(completed.phase, GamePhase::Completed);
        assert_eq!(completed.winner.as_deref(), Some(player_id.as_str()));

        let stats: (i64, i64, i64) = sqlx::query_as(
            "SELECT games_played, games_won, draws FROM player_game_stats \
             WHERE discord_user_id = $1 AND game_id = 'word-scramble'",
        )
        .bind(&player_id)
        .fetch_one(&runtime.pool)
        .await
        .expect("read player stats");
        assert_eq!(stats, (1, 1, 0));

        let achievement_ids: Vec<String> = sqlx::query_scalar(
            "SELECT achievement_id FROM player_achievements \
             WHERE discord_user_id = $1 ORDER BY achievement_id",
        )
        .bind(&player_id)
        .fetch_all(&runtime.pool)
        .await
        .expect("read initial achievements");
        assert_eq!(achievement_ids, ["first_clear", "first_victory"]);

        let wallet: (i64, i64) = sqlx::query_as(
            "SELECT balance, \
             (SELECT count(*) FROM wallet_ledger_entries WHERE discord_user_id = $1) \
             FROM player_wallets WHERE discord_user_id = $1",
        )
        .bind(&player_id)
        .fetch_one(&runtime.pool)
        .await
        .expect("read first-completion wallet");
        assert_eq!(wallet, (crate::wallet::FIRST_COMPLETION_REWARD, 1));

        let result_count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_results WHERE session_id = $1")
                .bind(&session.id)
                .fetch_one(&runtime.pool)
                .await
                .expect("read game result");
        assert_eq!(result_count, 1);

        assert!(matches!(
            runtime.act(&session.id, &player_id, None, "orbit").await,
            Err(GameRuntimeError::Domain(GameError::NotActive))
        ));
        let after_retry: (i64, i64, i64) = sqlx::query_as(
            "SELECT games_played, games_won, draws FROM player_game_stats \
             WHERE discord_user_id = $1 AND game_id = 'word-scramble'",
        )
        .bind(&player_id)
        .fetch_one(&runtime.pool)
        .await
        .expect("read stats after duplicate action");
        assert_eq!(after_retry, (1, 1, 0));
        let wallet_after_retry: i64 =
            sqlx::query_scalar("SELECT balance FROM player_wallets WHERE discord_user_id = $1")
                .bind(&player_id)
                .fetch_one(&runtime.pool)
                .await
                .expect("read wallet after duplicate action");
        assert_eq!(wallet_after_retry, crate::wallet::FIRST_COMPLETION_REWARD);
        let achievements_after_retry: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM player_achievements WHERE discord_user_id = $1",
        )
        .bind(&player_id)
        .fetch_one(&runtime.pool)
        .await
        .expect("read achievements after duplicate action");
        assert_eq!(achievements_after_retry, 2);
    }

    #[tokio::test]
    async fn repeated_game_completions_do_not_repeat_first_completion_currency() {
        let runtime = runtime().await;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let player_id = format!("wallet-{nonce}");

        for _ in 0..2 {
            let session = runtime
                .start(GameKind::WordScramble, &player_id, None)
                .await
                .expect("start another word scramble");
            runtime
                .act(&session.id, &player_id, None, "orbit")
                .await
                .expect("complete word scramble");
        }

        let wallet: (i64, i64) = sqlx::query_as(
            "SELECT balance, \
             (SELECT count(*) FROM wallet_ledger_entries WHERE discord_user_id = $1) \
             FROM player_wallets WHERE discord_user_id = $1",
        )
        .bind(&player_id)
        .fetch_one(&runtime.pool)
        .await
        .expect("read wallet after repeated completions");
        assert_eq!(wallet, (crate::wallet::FIRST_COMPLETION_REWARD, 1));

        let stats: i64 = sqlx::query_scalar(
            "SELECT games_played FROM player_game_stats \
             WHERE discord_user_id = $1 AND game_id = 'word-scramble'",
        )
        .bind(&player_id)
        .fetch_one(&runtime.pool)
        .await
        .expect("read repeat-completion stats");
        assert_eq!(stats, 2);
    }

    #[tokio::test]
    async fn creates_distinct_durable_sessions_and_canonical_ids() {
        let runtime = runtime().await;
        let first = runtime
            .start(GameKind::MemoryMatch, "player-1", Some("guild-1"))
            .await
            .expect("start");
        let second = runtime
            .start(GameKind::WordScramble, "player-1", Some("guild-1"))
            .await
            .expect("start");

        assert_ne!(first.id, second.id);
        assert!(first.id.starts_with("MB-"));
        assert_eq!(first.phase.to_string(), "active");
    }

    #[tokio::test]
    async fn multiplayer_lobbies_are_guild_scoped_and_reject_self_join() {
        let runtime = runtime().await;
        let lobby = runtime
            .start(GameKind::TicTacToe, "owner", Some("guild-1"))
            .await
            .expect("lobby");
        assert_eq!(lobby.phase.to_string(), "waiting for players");
        assert!(matches!(
            runtime.join(&lobby.id, "owner", Some("guild-1")).await,
            Err(GameRuntimeError::Domain(GameError::AlreadyJoined))
        ));
        assert!(matches!(
            runtime.join(&lobby.id, "guest", Some("guild-2")).await,
            Err(GameRuntimeError::Domain(GameError::WrongGuild))
        ));
        let started = runtime
            .join(&lobby.id.to_ascii_lowercase(), "guest", Some("guild-1"))
            .await
            .expect("join");
        assert_eq!(started.phase.to_string(), "active");
        assert_eq!(started.players.len(), 2);
    }

    #[tokio::test]
    async fn multiplayer_sessions_cannot_be_created_in_direct_messages() {
        let runtime = runtime().await;
        assert!(matches!(
            runtime.start(GameKind::ConnectFour, "owner", None).await,
            Err(GameRuntimeError::Domain(GameError::WrongGuild))
        ));
    }

    #[tokio::test]
    async fn private_session_reads_require_participant_membership() {
        let runtime = runtime().await;
        let session = runtime
            .start(GameKind::MemoryMatch, "owner", None)
            .await
            .expect("start");
        assert!(runtime.get(&session.id, "owner", None).await.is_ok());
        assert!(matches!(
            runtime.get(&session.id, "intruder", None).await,
            Err(GameRuntimeError::Domain(GameError::NotParticipant))
        ));
        assert!(matches!(
            runtime.get(&session.id, "owner", Some("guild-1")).await,
            Err(GameRuntimeError::Domain(GameError::NotParticipant))
        ));
    }

    #[tokio::test]
    async fn active_session_listing_is_participant_and_guild_scoped() {
        let runtime = runtime().await;
        let guild_session = runtime
            .start(GameKind::TicTacToe, "listing-owner", Some("listing-guild"))
            .await
            .expect("guild lobby");
        runtime
            .start(
                GameKind::WordScramble,
                "listing-other",
                Some("listing-guild"),
            )
            .await
            .expect("another player's session");
        runtime
            .start(
                GameKind::WordScramble,
                "listing-owner",
                Some("another-guild"),
            )
            .await
            .expect("session in another guild");
        let dm_session = runtime
            .start(GameKind::MemoryMatch, "listing-owner", None)
            .await
            .expect("DM session");
        let completed = runtime
            .start(GameKind::WordScramble, "listing-owner", None)
            .await
            .expect("completed session");
        runtime
            .act(&completed.id, "listing-owner", None, "orbit")
            .await
            .expect("complete word scramble");
        let abandoned = runtime
            .start(GameKind::MemoryMatch, "listing-owner", None)
            .await
            .expect("abandoned session");
        runtime
            .leave(&abandoned.id, "listing-owner", None)
            .await
            .expect("end session");

        let guild_sessions = runtime
            .list_active_for_player("listing-owner", Some("listing-guild"))
            .await
            .expect("list guild sessions");
        assert_eq!(guild_sessions.len(), 1);
        assert_eq!(guild_sessions[0].id, guild_session.id);

        let dm_sessions = runtime
            .list_active_for_player("listing-owner", None)
            .await
            .expect("list DM sessions");
        assert_eq!(dm_sessions.len(), 1);
        assert_eq!(dm_sessions[0].id, dm_session.id);
    }

    #[tokio::test]
    async fn active_session_listing_returns_all_sessions_within_capacity() {
        let runtime = runtime().await;
        for _ in 0..10 {
            runtime
                .start(
                    GameKind::MemoryMatch,
                    "listing-limit",
                    Some("listing-limit-guild"),
                )
                .await
                .expect("create session");
        }

        let sessions = runtime
            .list_active_for_player("listing-limit", Some("listing-limit-guild"))
            .await
            .expect("list sessions");
        assert_eq!(sessions.len(), 10);
    }

    #[tokio::test]
    async fn actions_are_scoped_to_participants_and_guilds() {
        let runtime = runtime().await;
        let lobby = runtime
            .start(GameKind::TicTacToe, "owner", Some("guild-1"))
            .await
            .expect("lobby");
        runtime
            .join(&lobby.id, "guest", Some("guild-1"))
            .await
            .expect("join");
        assert!(matches!(
            runtime
                .act(&lobby.id, "intruder", Some("guild-1"), "1,1")
                .await,
            Err(GameRuntimeError::Domain(
                GameError::NotYourTurn | GameError::NotParticipant
            ))
        ));
        assert!(matches!(
            runtime
                .act(&lobby.id, "owner", Some("guild-2"), "1,1")
                .await,
            Err(GameRuntimeError::Domain(GameError::WrongGuild))
        ));
        assert!(
            runtime
                .act(&lobby.id, "owner", Some("guild-1"), "1,1")
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn rejected_actions_do_not_mutate_persisted_state() {
        let runtime = runtime().await;
        let session = runtime
            .start(GameKind::MemoryMatch, "owner", None)
            .await
            .expect("start");
        let before = runtime
            .get(&session.id, "owner", None)
            .await
            .expect("read before");
        assert!(
            runtime
                .act(&session.id, "owner", None, "not-a-position")
                .await
                .is_err()
        );
        let after = runtime
            .get(&session.id, "owner", None)
            .await
            .expect("read after");
        assert_eq!(before, after);
    }

    #[tokio::test]
    async fn session_state_survives_runtime_reconstruction() {
        let runtime = runtime().await;
        let session = runtime
            .start(GameKind::WordScramble, "owner", None)
            .await
            .expect("start");
        let restarted = GameRuntime::new(runtime.pool.clone());

        let recovered = restarted
            .get(&session.id, "owner", None)
            .await
            .expect("recover the saved session from PostgreSQL");
        assert_eq!(recovered.id, session.id);
        assert_eq!(recovered.board, session.board);
    }

    #[tokio::test]
    async fn leaving_and_completion_are_durable_and_reject_further_actions() {
        let runtime = runtime().await;
        let session = runtime
            .start(GameKind::WordScramble, "owner", None)
            .await
            .expect("start");
        let ended = runtime
            .leave(&session.id, "owner", None)
            .await
            .expect("leave");
        assert_eq!(ended.phase.to_string(), "ended");
        assert!(matches!(
            runtime.act(&session.id, "owner", None, "orbit").await,
            Err(GameRuntimeError::Domain(GameError::NotActive))
        ));
    }
    #[tokio::test]
    async fn concurrent_button_actions_with_the_same_version_apply_once() {
        let runtime = runtime().await;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let player_id = format!("cv-{nonce}");
        let session = runtime
            .start(GameKind::MemoryMatch, &player_id, None)
            .await
            .expect("start memory match");

        let (first, second) = tokio::join!(
            runtime.act_at_version(&session.id, &player_id, None, "1", 0),
            runtime.act_at_version(&session.id, &player_id, None, "2", 0)
        );
        assert_eq!(first.is_ok() as usize + second.is_ok() as usize, 1);
        assert!(
            matches!(first, Err(GameRuntimeError::StaleAction))
                || matches!(second, Err(GameRuntimeError::StaleAction))
        );

        let snapshot = runtime
            .get(&session.id, &player_id, None)
            .await
            .expect("read final memory match state");
        assert_eq!(snapshot.action_count, 1);
    }

    #[tokio::test]
    async fn concurrent_duplicate_moves_are_serialized_by_the_session_row_lock() {
        let runtime = runtime().await;
        let lobby = runtime
            .start(GameKind::TicTacToe, "owner", Some("guild-race"))
            .await
            .expect("lobby");
        runtime
            .join(&lobby.id, "guest", Some("guild-race"))
            .await
            .expect("join");

        let (first, second) = tokio::join!(
            runtime.act(&lobby.id, "owner", Some("guild-race"), "1,1"),
            runtime.act(&lobby.id, "owner", Some("guild-race"), "1,1")
        );
        let successes = first.is_ok() as usize + second.is_ok() as usize;
        assert_eq!(successes, 1);

        let snapshot = runtime
            .get(&lobby.id, "owner", Some("guild-race"))
            .await
            .expect("read final session");
        assert_eq!(snapshot.action_count, 1);
    }

    #[tokio::test]
    async fn expired_sessions_are_removed_by_the_retention_cleanup() {
        let runtime = runtime().await;
        let session = runtime
            .start(GameKind::WordScramble, "owner", None)
            .await
            .expect("start");

        sqlx::query("UPDATE game_sessions SET expires_at = now() - interval '1 second' WHERE session_id = $1")
            .bind(&session.id)
            .execute(&runtime.pool)
            .await
            .expect("expire the test session");

        let database = Database::connect(&std::env::var("DATABASE_URL").expect("DATABASE_URL"))
            .await
            .expect("database");
        assert!(database.remove_expired_sessions().await.expect("cleanup") >= 1);
        assert!(matches!(
            runtime.get(&session.id, "owner", None).await,
            Err(GameRuntimeError::Domain(GameError::NotJoinable))
        ));
    }

    #[tokio::test]
    async fn rejects_unknown_persisted_state_versions() {
        let runtime = runtime().await;
        let session = runtime
            .start(GameKind::WordScramble, "owner", None)
            .await
            .expect("start");

        sqlx::query("UPDATE game_sessions SET state_version = 42 WHERE session_id = $1")
            .bind(&session.id)
            .execute(&runtime.pool)
            .await
            .expect("change version for the test");

        assert!(matches!(
            runtime.get(&session.id, "owner", None).await,
            Err(GameRuntimeError::UnsupportedStateVersion(42))
        ));
    }

    #[tokio::test]
    async fn active_session_capacity_is_scoped_and_released_after_completion_or_leave() {
        let runtime = runtime().await;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let player = format!("cap-{nonce}");
        let guild = format!("guild-{nonce}");
        let other_guild = format!("other-{nonce}");

        let completed = runtime
            .start(GameKind::WordScramble, &player, Some(&guild))
            .await
            .expect("start the first session");
        let mut sessions = Vec::new();
        for _ in 0..9 {
            sessions.push(
                runtime
                    .start(GameKind::MemoryMatch, &player, Some(&guild))
                    .await
                    .expect("start within active-session capacity"),
            );
        }

        assert!(matches!(
            runtime
                .start(GameKind::MemoryMatch, &player, Some(&guild))
                .await,
            Err(GameRuntimeError::Domain(GameError::SessionLimitReached))
        ));

        runtime
            .act(&completed.id, &player, Some(&guild), "orbit")
            .await
            .expect("completing a session releases one slot");
        runtime
            .start(GameKind::MemoryMatch, &player, Some(&guild))
            .await
            .expect("start after completion releases a slot");

        runtime
            .leave(&sessions[0].id, &player, Some(&guild))
            .await
            .expect("leaving a session releases another slot");
        runtime
            .start(GameKind::MemoryMatch, &player, Some(&guild))
            .await
            .expect("start after leaving releases a slot");

        runtime
            .start(GameKind::MemoryMatch, &player, Some(&other_guild))
            .await
            .expect("capacity is independent per guild");
        runtime
            .start(GameKind::MemoryMatch, &player, None)
            .await
            .expect("DM sessions have their own capacity scope");
    }

    #[tokio::test]
    async fn joining_respects_the_joiners_active_session_capacity() {
        let runtime = runtime().await;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let guest = format!("guest-{nonce}");
        let owner = format!("owner-{nonce}");
        let guild = format!("guild-{nonce}");

        for _ in 0..10 {
            runtime
                .start(GameKind::MemoryMatch, &guest, Some(&guild))
                .await
                .expect("fill guest active-session capacity");
        }

        let lobby = runtime
            .start(GameKind::TicTacToe, &owner, Some(&guild))
            .await
            .expect("create waiting lobby");
        assert!(matches!(
            runtime.join(&lobby.id, &guest, Some(&guild)).await,
            Err(GameRuntimeError::Domain(GameError::SessionLimitReached))
        ));

        let unchanged = runtime
            .get(&lobby.id, &owner, Some(&guild))
            .await
            .expect("read lobby after rejected join");
        assert_eq!(unchanged.phase, GamePhase::WaitingForPlayers);
        assert_eq!(unchanged.players.len(), 1);
    }

    #[tokio::test]
    async fn concurrent_starts_cannot_exceed_active_session_capacity() {
        let runtime = runtime().await;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let player = format!("p-{nonce}");
        let guild = format!("g-{nonce}");
        let mut starts = Vec::new();

        for _ in 0..12 {
            let runtime = runtime.clone();
            let player = player.clone();
            let guild = guild.clone();
            starts.push(tokio::spawn(async move {
                runtime
                    .start(GameKind::MemoryMatch, &player, Some(&guild))
                    .await
            }));
        }

        let mut started = 0;
        let mut limited = 0;
        for task in starts {
            match task.await.expect("join session-start task") {
                Ok(_) => started += 1,
                Err(GameRuntimeError::Domain(GameError::SessionLimitReached)) => limited += 1,
                Err(error) => panic!("unexpected session-start error: {error}"),
            }
        }

        assert_eq!(started, 10);
        assert_eq!(limited, 2);
        let active = runtime
            .list_active_for_player(&player, Some(&guild))
            .await
            .expect("list sessions after concurrent starts");
        assert_eq!(active.len(), 10);
    }

    #[tokio::test]
    async fn leaving_waits_for_account_deletion_before_mutating_a_session() {
        use crate::database::{Database, wait_for_player_lock_waiters};
        use crate::profile::ProfileStore;

        let runtime = runtime().await;
        let profiles = ProfileStore::new(runtime.pool.clone());
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let player_id = format!("leave-{nonce}");
        let session = runtime
            .start(GameKind::MemoryMatch, &player_id, None)
            .await
            .expect("start a private session");

        let lock_key: i64 =
            sqlx::query_scalar("SELECT hashtextextended('moonbyte:user:' || $1, 0)")
                .bind(&player_id)
                .fetch_one(&runtime.pool)
                .await
                .expect("derive the player advisory lock key");
        let mut blocker = runtime.pool.begin().await.expect("begin lock blocker");
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(lock_key)
            .execute(&mut *blocker)
            .await
            .expect("hold the player advisory lock");

        let deletion = tokio::spawn({
            let profiles = profiles.clone();
            let player_id = player_id.clone();
            async move { profiles.delete_account(&player_id).await }
        });
        wait_for_player_lock_waiters(&runtime.pool, lock_key, 1).await;

        let leaving = tokio::spawn({
            let runtime = runtime.clone();
            let player_id = player_id.clone();
            let session_id = session.id.clone();
            async move { runtime.leave(&session_id, &player_id, None).await }
        });
        wait_for_player_lock_waiters(&runtime.pool, lock_key, 2).await;

        blocker
            .commit()
            .await
            .expect("release queued account operations");
        let deletion = deletion
            .await
            .expect("join account deletion")
            .expect("delete the player account");
        assert!(deletion.profile_removed);

        assert!(matches!(
            leaving.await.expect("join leave operation"),
            Err(GameRuntimeError::PlayerNotReady)
        ));
        let session_exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM game_sessions WHERE session_id = $1)")
                .bind(&session.id)
                .fetch_one(&runtime.pool)
                .await
                .expect("inspect deleted session");
        assert!(!session_exists);
    }
}
