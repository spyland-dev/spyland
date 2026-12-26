/*
 *  spyland-lib — public library API for accessing spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

//! This module is used to work with spyland's [session](spyland_core::Session) database. Here you
//! can find the database wrapper [`Database`].
//!
//! # Database quering
//!
//! [Database] does not publicize either the [SqlitePool] or direct SQL queries. This is a convenient
//! wrapper of spyland's database.
//!
//! Use [`Database::query_filtered`] with the [QueryFilter] to query the sessions you need. Note that this
//! module is using [`SessionSql`] instead of the regular core [sessions](spyland_core::Session).
//! They are an unwrapped representation for the SQLx compatibility. However, [`SessionSql`] and
//! [Session](spyland_core::Session) have a pair `from()` methods that you can use to convert them.
//!
//! # Versioning
//!
//! When a breaking change occurs, we need to create a separate schema version. We support backwards
//! compatibility for spyland databases.
//!
//! The old schema versions offer a `migrate` function, which you can use to convert an old database
//! to the next available version. [Database] works with old databases in read-write mode fine, but it
//! never converts them automatically, so you need to do it manually (backup recommended).
//!
//! See [`schema`], [`SchemaVersion`], [`schema::v0`], [`schema::v0::migrate`].
//!
//! # Errors
//!
//! This module doesn't have its own error type; it is returning only [`sqlx::Error`]. However, if
//! the `path` module is enabled, you may encounter that [`Database::open_default()`] returns
//! [OpenDefaultError], that sources either from [`sqlx::Error`] or from [`crate::path::PathError`].

use schema::SchemaVersion;
pub use schema::v1::SessionSql;
use std::path::Path;
#[cfg(feature = "path")]
use thiserror::Error;

use sqlx::{
    SqlitePool, query, query_as,
    sqlite::{SqliteConnectOptions, SqliteQueryResult},
};

pub mod schema;

#[cfg(test)]
mod tests;

/// Specifies the sorting order of query results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    /// Sort in ascending order (smallest/oldest first).
    Ascending,
    /// Sort in descending order (largest/newest first).
    Descending,
}

/// A filter structure to customize database queries for sessions.
///
/// Contains options to filter by overlapping time range, limit the number of returned entries,
/// paginate results using an offset, and specify the sorting order.
#[derive(Debug, Clone, Default)]
pub struct QueryFilter {
    /// Inclusive lower bound of the time range, represented as a Unix timestamp.
    ///
    /// A session matches when its end is at or after this timestamp. Returned session
    /// timestamps are not clipped to the requested range.
    pub from: Option<i64>,
    /// Inclusive upper bound of the time range, represented as a Unix timestamp.
    ///
    /// A session matches when its start is at or before this timestamp. Returned session
    /// timestamps are not clipped to the requested range.
    pub to: Option<i64>,

    /// Maximum number of sessions to return.
    pub limit: Option<i64>,
    /// Number of sessions to skip before returning results (used for pagination).
    pub offset: Option<i64>,

    /// Optional sorting order based on session duration (end - start).
    pub sort_by_duration: Option<SortOrder>,
    /// Optional sorting order based on session start time.
    pub sort_by_start: Option<SortOrder>,
}

type Result<T> = std::result::Result<T, sqlx::Error>;

/// Useful wrapper to manage database.
pub struct Database {
    pool: SqlitePool,
    version: SchemaVersion,
}

#[cfg(feature = "path")]
#[derive(Error, Debug)]
/// Errors returned when opening the database at its default path.
pub enum OpenDefaultError {
    #[error("{source}")]
    /// The SQLite database could not be opened.
    SqlxError {
        /// The SQLx error that caused the failure.
        #[from]
        source: sqlx::Error,
    },
    #[error("failed to resolve path: '{source}'")]
    /// The default database path could not be resolved or prepared.
    PathResolvingError {
        /// The path error that caused the failure.
        #[from]
        source: crate::path::PathError,
    },
}

impl Database {
    /// Creates [`Database`] from [`SqliteConnectOptions`].
    pub async fn with_options(options: SqliteConnectOptions) -> Result<Self> {
        Self::from_pool(SqlitePool::connect_with(options).await?).await
    }

    /// Creates [`Database`] from the [`SqlitePool`].
    ///
    /// # Errors
    ///
    /// It uses [`schema::inspect`] to detect the version from the `pool`.
    /// If inspecting somehow fails, it returns its error.
    pub async fn from_pool(pool: SqlitePool) -> Result<Self> {
        Ok(Self {
            version: schema::inspect(&pool).await?,
            pool,
        })
    }

    /// Opens database by its path.
    ///
    /// # Arguments
    ///
    /// - `path` --- path to the SQLite database file
    /// - `create_if_missing` --- creates file if its missing
    ///
    /// # Example
    /// ```no_run
    /// use spyland_lib::db::Database;
    ///
    /// # #[tokio::main]
    /// # async fn main() -> Result<(), sqlx::Error> {
    /// let db = Database::open("/path/to/database.sqlite", true).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn open(path: impl AsRef<Path>, create_if_missing: bool) -> Result<Self> {
        Self::from_pool(
            SqlitePool::connect_with(
                SqliteConnectOptions::new()
                    .filename(path)
                    .create_if_missing(create_if_missing),
            )
            .await?,
        )
        .await
    }

    #[cfg(feature = "path")]
    /// Opens database by [`crate::path::ensure_database_path`].
    ///
    /// # Errors
    ///
    /// Returns an exclusive [`OpenDefaultError`] type that can mean either an error
    /// at the SQLx side ([`OpenDefaultError::SqlxError`]) or at path resolving
    /// ([`OpenDefaultError::PathResolvingError`]).
    pub async fn open_default() -> std::result::Result<Self, OpenDefaultError> {
        Ok(Self::open(crate::path::ensure_database_path()?, false).await?)
    }

    /// Read-only opens database by its path.
    ///
    /// # Example
    /// ```no_run
    /// use spyland_lib::db::Database;
    ///
    /// # #[tokio::main]
    /// # async fn main() -> Result<(), sqlx::Error> {
    /// let db = Database::open_readonly("/path/to/database.sqlite").await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn open_readonly(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_pool(
            SqlitePool::connect_with(SqliteConnectOptions::new().filename(path).read_only(true))
                .await?,
        )
        .await
    }

    /// Creates table if not exists.
    ///
    /// It requires a mutable self because if it initializes the SQL table,
    /// then it needs to define the version in its internal state.
    pub async fn create(&mut self) -> Result<()> {
        let has_sessions: bool = sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT 1
                FROM sqlite_schema
                WHERE type = 'table' AND name = 'sessions'
            )",
        )
        .fetch_one(&self.pool)
        .await?;

        if !has_sessions {
            let mut tx = self.pool.begin().await?;

            query!(
                // still needs IF NOT EXISTS because of compile-time checks
                "
                CREATE TABLE IF NOT EXISTS sessions (
                    start INTEGER NOT NULL,
                    end INTEGER NOT NULL,

                    app_id TEXT,
                    workspace INTEGER
                )
                ",
            )
            .execute(&mut *tx)
            .await?;

            query!("PRAGMA user_version = 1").execute(&mut *tx).await?;

            tx.commit().await?;

            // Use this hard-coded value to ensure that we change
            // this method manually when we create a new version.
            self.version = SchemaVersion::NoisaV1;
        };

        Ok(())
    }

    /// Inserts [`SessionSql`] to the table.
    pub async fn insert(&self, session: SessionSql) -> Result<SqliteQueryResult> {
        match self.version {
            SchemaVersion::PreReleaseV0 => schema::v0::insert(&session.into(), &self.pool).await,
            _ => {
                query!(
                    "
                    INSERT INTO sessions (start, end, app_id, workspace)
                    VALUES (?1, ?2, ?3, ?4)
                    ",
                    session.start,
                    session.end,
                    session.app_id,
                    session.workspace,
                )
                .execute(&self.pool)
                .await
            }
        }
    }

    /// Returns all elements from the table.
    pub async fn query_all(&self) -> Result<Vec<SessionSql>> {
        match self.version {
            SchemaVersion::PreReleaseV0 => Ok(schema::v0::query_all(&self.pool)
                .await?
                .into_iter()
                .map(schema::v0::SessionSql::into)
                .collect()),
            _ => {
                query_as!(
                    SessionSql,
                    "SELECT start, end, app_id, workspace FROM sessions"
                )
                .fetch_all(&self.pool)
                .await
            }
        }
    }

    /// Returns all elements from the table that intersect with the specified range.
    ///
    /// Returned sessions retain their original start and end timestamps; they are not clipped
    /// to the requested range.
    ///
    /// # Arguments
    ///
    /// - `from` --- inclusive lower bound of the range
    /// - `to` --- inclusive upper bound of the range
    pub async fn query_range(&self, from: i64, to: i64) -> Result<Vec<SessionSql>> {
        self.query_filtered(QueryFilter {
            from: Some(from),
            to: Some(to),
            ..Default::default()
        })
        .await
    }

    /// Returns the most recent sessions, sorted descending by start time.
    ///
    /// # Arguments
    /// - `n` --- the maximum number of sessions to return
    pub async fn query_last(&self, n: i64) -> Result<Vec<SessionSql>> {
        self.query_filtered(QueryFilter {
            limit: Some(n),
            sort_by_start: Some(SortOrder::Descending),
            ..Default::default()
        })
        .await
    }

    /// Returns filtered elements from the table based on the provided filter options.
    ///
    /// # Arguments
    /// - `filter` --- the query filters, sorting, and pagination configuration to apply
    ///
    /// # Example
    ///
    /// ```no_run
    /// use spyland_lib::db::{Database, SortOrder, QueryFilter};
    ///
    /// # #[tokio::main]
    /// # async fn main() -> Result<(), sqlx::Error> {
    /// # let mut db = Database::open("/path/to/database.sqlite", true).await?;
    /// db.create().await?;
    ///
    /// let filter = QueryFilter {
    ///     from: Some(0),
    ///     to: Some(86400),
    ///     limit: Some(100),
    ///     offset: None,
    ///     sort_by_duration: Some(SortOrder::Ascending),
    ///     sort_by_start: None,
    /// };
    ///
    /// let sessions = db.query_filtered(filter).await?;
    ///
    /// # Ok(())
    /// # }
    /// ```
    pub async fn query_filtered(&self, filter: QueryFilter) -> Result<Vec<SessionSql>> {
        let sort_duration = match filter.sort_by_duration {
            Some(SortOrder::Ascending) => Some("duration_asc"),
            Some(SortOrder::Descending) => Some("duration_desc"),
            None => None,
        };
        let sort_start = match filter.sort_by_start {
            Some(SortOrder::Ascending) => Some("start_asc"),
            Some(SortOrder::Descending) => Some("start_desc"),
            None => None,
        };

        query_as!(
            SessionSql,
            r#"
            SELECT start, end, app_id, workspace
            FROM sessions
            WHERE (?1 IS NULL OR end >= ?1)
              AND (?2 IS NULL OR start <= ?2)
              AND (?1 IS NULL OR ?2 IS NULL OR ?1 <= ?2)
            ORDER BY
              CASE WHEN ?3 = 'duration_asc' THEN (end - start) END ASC,
              CASE WHEN ?3 = 'duration_desc' THEN (end - start) END DESC,
              CASE WHEN ?4 = 'start_asc' THEN start END ASC,
              CASE WHEN ?4 = 'start_desc' THEN start END DESC,
              CASE WHEN ?3 IS NULL AND ?4 IS NULL THEN start END ASC
            LIMIT COALESCE(?5, -1) OFFSET COALESCE(?6, 0)
            "#,
            filter.from,
            filter.to,
            sort_duration,
            sort_start,
            filter.limit,
            filter.offset
        )
        .fetch_all(&self.pool)
        .await
    }

    /// Updates a session entry by its row ID.
    ///
    /// # Arguments
    ///
    /// - `rowid` --- the internal SQLite row ID
    /// - `session` --- the updated session data
    ///
    /// # Example
    /// ```
    /// use spyland_core::{Session, State};
    /// use spyland_lib::db::Database;
    ///
    /// # #[tokio::main]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # let temp_file = tempfile::NamedTempFile::new()?;
    /// # let mut db = Database::open(temp_file.path(), true).await?;
    /// db.create().await?;
    ///
    /// let session = Session {
    ///     start: 0,
    ///     end: 100,
    ///     state: State::Active {
    ///         app_id: "firefox".to_string(),
    ///         workspace: None,
    ///     },
    /// };
    /// db.insert(session.into()).await?;
    ///
    /// /* inserting another sessions */
    /// # let session = Session { start: 101, end: 150, state: State::Idle };
    /// # db.insert(session.into()).await?;
    ///
    /// let session = Session {
    ///     start: 0,
    ///     end: 100,
    ///     state: State::Active {
    ///         app_id: "firefox".to_string(),
    ///         workspace: Some(1),
    ///     }
    /// };
    /// db.update_by_rowid(1, session.clone().into()).await?;
    ///
    /// # let sessions = db.query_all().await?;
    /// # assert_eq!(sessions[0], session.into());
    /// # Ok(())
    /// # }
    /// ```
    pub async fn update_by_rowid(
        &self,
        rowid: i64,
        session: SessionSql,
    ) -> Result<SqliteQueryResult> {
        match self.version {
            SchemaVersion::PreReleaseV0 => {
                schema::v0::update(&session.into(), Some(rowid), &self.pool).await
            }
            _ => {
                query!(
                    "
                    UPDATE sessions
                    SET start = ?1, end = ?2, app_id = ?3, workspace = ?4
                    WHERE rowid = ?5
                    ",
                    session.start,
                    session.end,
                    session.app_id,
                    session.workspace,
                    rowid,
                )
                .execute(&self.pool)
                .await
            }
        }
    }

    /// Updates the last (most recent) session entry.
    ///
    /// This updates the session with the highest `rowid`.
    ///
    /// # Arguments
    /// - `session` --- the updated session data
    ///
    /// # Example
    /// ```
    /// use spyland_core::{Session, State};
    /// use spyland_lib::db::Database;
    ///
    /// # #[tokio::main]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # let temp_file = tempfile::NamedTempFile::new()?;
    /// # let mut db = Database::open(temp_file.path(), true).await?;
    /// db.create().await?;
    ///
    /// let mut session = Session {
    ///     start: 0,
    ///     end: 100,
    ///     state: State::Active {
    ///         app_id: "firefox".to_string(),
    ///         workspace: Some(1),
    ///     },
    /// };
    /// db.insert(session.clone().into()).await?;
    ///
    /// session.end += 100; // Extend the current session
    ///
    /// // Apply updates here
    /// db.update_last(session.clone().into()).await?;
    /// # let sessions = db.query_all().await?;
    /// # assert_eq!(sessions[0], session.into());
    /// # Ok(())
    /// # }
    /// ```
    pub async fn update_last(&self, session: SessionSql) -> Result<SqliteQueryResult> {
        match self.version {
            SchemaVersion::PreReleaseV0 => {
                schema::v0::update(&session.into(), None, &self.pool).await
            }
            _ => {
                query!(
                    "
                    UPDATE sessions
                    SET start = ?1, end = ?2, app_id = ?3, workspace = ?4
                    WHERE rowid = (SELECT MAX(rowid) FROM sessions)
                    ",
                    session.start,
                    session.end,
                    session.app_id,
                    session.workspace,
                )
                .execute(&self.pool)
                .await
            }
        }
    }

    /// Getter for current schema version.
    pub fn version(&self) -> &SchemaVersion {
        &self.version
    }
}
