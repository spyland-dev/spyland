/*
 *  spyland-lib — public library API for accessing spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Database schema versions and version-specific SQL implementations.
//!
//! [`SchemaVersion`] represents the value stored in SQLite's `PRAGMA user_version`.
//! The [`v0`] and [`v1`] submodules contain code for their respective table layouts.
//! [`inspect`] reads the version marker; it does not validate the full table structure
//! or perform a migration.

/// A database schema version identified by its `PRAGMA user_version` value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum SchemaVersion {
    /// The database contains an unrecognized version marker.
    Unknown = -1,
    /// The pre-release (0.8 and below) schema, which stores the
    /// `is_active` column. See [this version module](v0).
    PreReleaseV0,
    /// The current schema. Noisa stands for "No Is_Active", which is a
    /// single change compared to the [previous](Self::PreReleaseV0) version.
    NoisaV1,
}

impl std::fmt::Display for SchemaVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let string = match self {
            SchemaVersion::Unknown => "Unknown",
            SchemaVersion::PreReleaseV0 => "v0 Pre-release",
            SchemaVersion::NoisaV1 => "v1 'Noisa'",
        };
        write!(f, "{string}")
    }
}

/// Converts an SQLite `user_version` integer into a known schema version.
///
/// Values other than `0` and `1` are represented by [`SchemaVersion::Unknown`].
impl From<i64> for SchemaVersion {
    fn from(value: i64) -> Self {
        match value {
            0 => SchemaVersion::PreReleaseV0,
            1 => SchemaVersion::NoisaV1,
            _ => SchemaVersion::Unknown,
        }
    }
}

/// Errors that can occur while migrating a database schema.
#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    /// An SQLite operation required by the migration failed.
    #[error("migration failed due to database error")]
    SqlxError {
        /// The SQLx error that caused the failure.
        #[from]
        source: sqlx::Error,
    },

    /// The database did not have the version expected by the migration.
    #[error("migration failed because db version is {0}")]
    UnexpectedVersion(
        /// The version found in the database.
        SchemaVersion,
    ),
}

/// Reads the schema version marker from SQLite's `PRAGMA user_version`.
///
/// This only inspects the stored version number; it does not check that the
/// database tables match that version and does not change the database.
///
/// # Errors
///
/// Returns an [`sqlx::Error`] if the version query cannot be executed or read.
pub async fn inspect(pool: &sqlx::SqlitePool) -> Result<SchemaVersion, sqlx::Error> {
    let version = sqlx::query!("PRAGMA user_version")
        .fetch_one(pool)
        .await?
        .user_version;

    Ok(version.map_or_else(|| SchemaVersion::Unknown, SchemaVersion::from))
}

/// Version marker used by the current database schema.
pub const VERSION: SchemaVersion = SchemaVersion::NoisaV1;

pub mod v0;
pub mod v1;
