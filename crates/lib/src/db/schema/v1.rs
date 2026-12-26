/*
 *  spyland-lib — public library API for accessing spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Row representation for the current database schema.
//!
//! Unlike the pre-release [`crate::db::schema::v0`] representation, this schema omits
//! `is_active`; an active session is represented by a non-null `app_id`.

use spyland_core::{Session, State};

/// A database representation for [`Session`].
///
/// Used to convert and store [`Session`] data in SQLite.
#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct SessionSql {
    /// Start time in seconds
    pub start: i64,
    /// End time in seconds
    pub end: i64,

    /// Application identifier.
    ///
    /// Only [`Some`] if this is an active session.
    pub app_id: Option<String>,
    /// Workspace number.
    ///
    /// Unlike [`SessionSql::app_id`], it may be [`None`] even if this is an active session
    /// because of some compositors may not have workspaces at all (see [`State`]).
    pub workspace: Option<i64>,
}

impl From<Session> for SessionSql {
    fn from(session: Session) -> Self {
        let (app_id, workspace) = if let State::Active {
            app_id: a,
            workspace: w,
        } = session.state
        {
            (Some(a), w.map(|i| i as i64))
        } else {
            (None, None)
        };

        Self {
            start: session.start,
            end: session.end,

            app_id,
            workspace,
        }
    }
}

impl From<SessionSql> for Session {
    fn from(value: SessionSql) -> Self {
        if let Some(app_id) = value.app_id {
            Self {
                start: value.start,
                end: value.end,

                state: State::Active {
                    app_id,
                    workspace: value.workspace.and_then(|i| i.try_into().ok()),
                },
            }
        } else {
            Self {
                start: value.start,
                end: value.end,

                state: State::Idle,
            }
        }
    }
}
