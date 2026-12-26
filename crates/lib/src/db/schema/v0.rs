/*
 *  spyland-lib — public library API for accessing spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Compatibility operations for the pre-release database schema.
//!
//! This layout stores `is_active` alongside `start`, `end`, `app_id`, and
//! `workspace`. The current [`crate::db::schema::v1`] schema derives active state from
//! `app_id` instead. These helpers adapt legacy rows and SQL for use by [Database].
//!
//! [Database]: crate::db::Database

use super::{SchemaVersion, inspect};
use crate::db::{Result, SessionSql as SessionSqlCurrent, schema::MigrationError};
use sqlx::{SqlitePool, query, query_as, sqlite::SqliteQueryResult};

/// A row representation for the legacy schema, including its `is_active` column.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SessionSql {
    /// Start time in seconds
    pub start: i64,
    /// End time in seconds
    pub end: i64,

    /// Is active session
    ///
    /// This field determines some other fields:
    /// - [`Self::app_id`] will only have a value ([`Some`]) if this field equals `true`.
    /// - [`Self::workspace`] will never have a value ([`None`]) if this field equals `false`.
    ///
    /// See more documentation for these fields.
    pub is_active: bool,

    /// Application identifier.
    ///
    /// Only [`Some`] if this is an active session.
    /// See [`Self::is_active`]
    pub app_id: Option<String>,
    /// Workspace number.
    ///
    /// Unlike [`Self::app_id`], it may be [`None`] even if [`SessionSql::is_active`] equals
    /// `true`, because of some compositors may not have workspaces at all (see [`State`]).
    ///
    /// [`State`]: spyland_core::State
    pub workspace: Option<i64>,
}

impl From<SessionSqlCurrent> for SessionSql {
    fn from(value: SessionSqlCurrent) -> Self {
        Self {
            start: value.start,
            end: value.end,
            is_active: value.app_id.is_some(),
            app_id: value.app_id,
            workspace: value.workspace,
        }
    }
}

#[allow(clippy::from_over_into)]
impl Into<SessionSqlCurrent> for SessionSql {
    fn into(self) -> SessionSqlCurrent {
        SessionSqlCurrent {
            start: self.start,
            end: self.end,
            app_id: self.app_id,
            workspace: self.workspace,
        }
    }
}

/// Inserts a row using the legacy table layout.
///
/// # Errors
///
/// Returns an SQLx error if insertion fails.
pub async fn insert(session: &SessionSql, pool: &SqlitePool) -> Result<SqliteQueryResult> {
    query(
        "
        INSERT INTO sessions (start, end, is_active, app_id, workspace)
        VALUES (?1, ?2, ?3, ?4, ?5)
        ",
    )
    .bind(session.start)
    .bind(session.end)
    .bind(session.is_active)
    .bind(session.app_id.clone())
    .bind(session.workspace)
    .execute(pool)
    .await
}

/// Reads all rows using the legacy row representation.
///
/// # Errors
///
/// Returns an SQLx error if the query fails or rows cannot be decoded.
pub async fn query_all(pool: &SqlitePool) -> Result<Vec<SessionSql>> {
    let sessions: Vec<SessionSql> = query_as("SELECT * FROM sessions").fetch_all(pool).await?;

    Ok(sessions.into_iter().collect())
}

/// Updates a row in the legacy table.
///
/// When `row_id` is [`Some`], the row with that SQLite rowid is updated.
/// When it is [`None`], the row with the greatest rowid is updated.
///
/// # Errors
///
/// Returns an SQLx error if the update fails.
pub async fn update(
    session: &SessionSql,
    row_id: Option<i64>,
    pool: &SqlitePool,
) -> Result<SqliteQueryResult> {
    let row_id = match row_id {
        Some(i) => &i.to_string(),
        None => "(SELECT MAX(rowid) FROM sessions)",
    };

    query(&format!(
        "
        UPDATE sessions
        SET start = ?1, end = ?2, is_active = ?3, app_id = ?4, workspace = ?5
        WHERE rowid = {row_id}
        "
    ))
    .bind(session.start)
    .bind(session.end)
    .bind(session.is_active)
    .bind(session.app_id.clone())
    .bind(session.workspace)
    .execute(pool)
    .await
}

/// Migrates a pre-release database to the [current schema](SchemaVersion::NoisaV1).
///
/// The operation copies the common session columns into a replacement table,
/// removes the legacy `is_active` column, and sets the schema version to
/// [`super::VERSION`]. It does not create a backup; the caller is responsible
/// for any backup policy before invoking this function.
///
/// # Errors
///
/// Returns [`MigrationError::UnexpectedVersion`] if the database is not
/// marked as [`SchemaVersion::PreReleaseV0`], or
/// [`MigrationError::SqlxError`] if a database operation fails.
pub async fn migrate(pool: &SqlitePool) -> std::result::Result<(), MigrationError> {
    let version = inspect(pool).await?;

    if version != SchemaVersion::PreReleaseV0 {
        return Err(MigrationError::UnexpectedVersion(version));
    }

    let mut tx = pool.begin().await?;

    query(
        "
        CREATE TABLE _sessions (
            start INTEGER NOT NULL,
            end INTEGER NOT NULL,

            app_id TEXT,
            workspace INTEGER
        )
        ",
    )
    .execute(&mut *tx)
    .await?;

    query(
        "
        INSERT INTO _sessions (rowid, start, end, app_id, workspace)
        SELECT rowid, start, end, app_id, workspace
        FROM sessions
        ORDER BY rowid
        ",
    )
    .execute(&mut *tx)
    .await?;

    query("DROP TABLE sessions").execute(&mut *tx).await?;

    query("ALTER TABLE _sessions RENAME TO sessions")
        .execute(&mut *tx)
        .await?;

    query("PRAGMA user_version = 1").execute(&mut *tx).await?;

    tx.commit().await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::SessionSql;
    use crate::db::{
        Database, SessionSql as SessionSqlCurrent,
        schema::{SchemaVersion, inspect},
    };
    use sqlx::{Row, SqlitePool};

    async fn create(pool: &SqlitePool) {
        sqlx::query(
            "CREATE TABLE sessions (
                start INTEGER NOT NULL,
                end INTEGER NOT NULL,

                is_active BOOLEAN NOT NULL,

                app_id TEXT,
                workspace INTEGER
            )",
        )
        .execute(pool)
        .await
        .expect("Creation table failed");
    }

    #[sqlx::test]
    async fn insertion_test(pool: SqlitePool) {
        create(&pool).await;

        let session = SessionSql {
            start: 0,
            end: 10,
            is_active: true,
            app_id: Some("org.telegram.desktop".into()),
            workspace: None,
        };

        super::insert(&session, &pool)
            .await
            .expect("Insertion failed");

        let queried: SessionSql = sqlx::query_as("SELECT * FROM sessions")
            .fetch_one(&pool)
            .await
            .expect("Querying failed");

        assert!(queried.is_active);
        assert_eq!(session, queried);
    }

    #[sqlx::test]
    async fn querying_test(pool: SqlitePool) {
        create(&pool).await;

        let first_session = SessionSql {
            start: 0,
            end: 100,
            is_active: true,
            app_id: Some("steam".into()),
            workspace: Some(3),
        };

        super::insert(&first_session, &pool)
            .await
            .expect("Insertion failed");

        let second_session = SessionSql {
            start: 101,
            end: 200,
            is_active: true,
            app_id: Some("firefox".into()),
            workspace: Some(1),
        };

        super::insert(&second_session, &pool)
            .await
            .expect("Insertion failed");

        let third_session = SessionSql {
            start: 201,
            end: 250,
            is_active: true,
            app_id: None,
            workspace: None,
        };

        super::insert(&third_session, &pool)
            .await
            .expect("Insertion failed");

        let sessions = super::query_all(&pool).await.expect("Querying all failed");

        assert_eq!(sessions[0], first_session);
        assert_eq!(sessions[1], second_session);
        assert_eq!(sessions[2], third_session);
    }

    #[sqlx::test]
    async fn update_last_test(pool: SqlitePool) {
        create(&pool).await;

        let session = SessionSql {
            // Incorrect session
            start: 110,
            end: 100,
            is_active: true,
            app_id: None,
            workspace: Some(0),
        };

        super::insert(&session, &pool)
            .await
            .expect("Insertion failed");

        let session = SessionSql {
            start: 11,
            end: 100,
            is_active: true,
            app_id: Some("firefox".into()),
            workspace: Some(1),
        };

        super::update(&session, None, &pool)
            .await
            .expect("Update last failed");

        let queried = super::query_all(&pool).await.expect("Querying all failed");

        assert_eq!(queried.len(), 1);
        assert_eq!(queried[0], session);
    }

    #[sqlx::test]
    async fn db_compatibility_querying_test(pool: SqlitePool) {
        create(&pool).await;

        let first_session = SessionSql {
            start: 0,
            end: 200,
            is_active: true,
            app_id: Some("zen".into()),
            workspace: Some(1),
        };

        super::insert(&first_session, &pool)
            .await
            .expect("Database insertion failed");

        let second_session = SessionSql {
            start: 201,
            end: 500,
            is_active: false,
            app_id: None,
            workspace: None,
        };

        super::insert(&second_session, &pool)
            .await
            .expect("Database insertion failed");

        let third_session = SessionSql {
            start: 501,
            end: 600,
            is_active: true,
            app_id: Some("steam".into()),
            workspace: Some(3),
        };

        super::insert(&third_session, &pool)
            .await
            .expect("Database insertion failed");

        let omitted_session = SessionSql {
            start: 620,
            end: 700,
            is_active: false,
            app_id: None,
            workspace: None,
        };

        super::insert(&omitted_session, &pool)
            .await
            .expect("Database insertion failed");

        let db = Database::from_pool(pool).await.unwrap();

        // All query_ functions in Database uses query_filtered() as a base
        let db_queried = db
            .query_range(0, 600)
            .await
            .expect("Database querying failed");
        // Querying all for simplicity
        let we_queried = super::query_all(&db.pool)
            .await
            .expect("Our querying failed");

        assert_eq!(db_queried.len(), 3);

        assert_eq!(we_queried[0], first_session);
        assert_eq!(db_queried[0], first_session.into());

        assert_eq!(we_queried[1], second_session);
        assert_eq!(db_queried[1], second_session.into());

        assert_eq!(we_queried[2], third_session);
        assert_eq!(db_queried[2], third_session.into());
    }

    #[sqlx::test]
    async fn migration_test(pool: SqlitePool) {
        create(&pool).await;

        assert_eq!(inspect(&pool).await.unwrap(), SchemaVersion::PreReleaseV0);

        let first_session = SessionSql {
            start: 0,
            end: 150,
            is_active: true,
            app_id: Some("zen".into()),
            workspace: Some(1),
        };

        super::insert(&first_session, &pool)
            .await
            .expect("Insertion failed");

        let second_session = SessionSql {
            start: 151,
            end: 200,
            is_active: true,
            app_id: Some("portal2_linux".into()),
            workspace: Some(3),
        };

        super::insert(&second_session, &pool)
            .await
            .expect("Insertion failed");

        let third_session = SessionSql {
            start: 201,
            end: 300,
            is_active: true,
            app_id: None,
            workspace: None,
        };

        super::insert(&third_session, &pool)
            .await
            .expect("Insertion failed");

        super::migrate(&pool).await.expect("Migration failed");

        assert_eq!(inspect(&pool).await.unwrap(), SchemaVersion::NoisaV1);

        let queried: Vec<SessionSqlCurrent> = sqlx::query_as("SELECT * FROM sessions")
            .fetch_all(&pool)
            .await
            .expect("Querying failed");

        assert_eq!(queried.len(), 3);
        assert_eq!(queried[0], first_session.into());
        assert_eq!(queried[1], second_session.into());
        assert_eq!(queried[2], third_session.into());

        let rows = sqlx::query("PRAGMA table_xinfo(sessions)")
            .fetch_all(&pool)
            .await
            .expect("Pragma failed");

        let actual: Vec<(&str, &str, i64)> = rows
            .iter()
            .map(|row| (row.get("name"), row.get("type"), row.get("notnull")))
            .collect();

        assert_eq!(
            actual,
            vec![
                ("start", "INTEGER", 1),
                ("end", "INTEGER", 1),
                ("app_id", "TEXT", 0),
                ("workspace", "INTEGER", 0),
            ],
        );
    }
}
