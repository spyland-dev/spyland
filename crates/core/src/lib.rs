/*
 *  spyland-core — session tracking engine
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Screen-time tracking abstractions for the spyland project.
//!
//! There are two types: [`State`] and [`Session`]. [`State`] represents what the user is doing,
//! while [`Session`] represents when the user did it. Those two types are basically what you need.
//!
//! Because this crate exclusively focuses on its own data types,
//! it does not include [`Result`] and (primarily) ensures panic safety.

#![deny(missing_docs)]
#![deny(rustdoc::broken_intra_doc_links)]

pub mod analytics;

pub mod manager;

/// User state with its time.
///
/// [`State`] tells what the user did; this structure adds time to it,
/// which constitutes an user session. The time format should be a Unix timestamp in seconds.
#[derive(Clone)]
pub struct Session {
    /// Session start time.
    pub start: i64,

    /// Session end time.
    pub end: i64,

    /// User state during this time.
    pub state: State,
}

/// User state abstraction.
///
/// Represents what the user did. Used within [Session] to
/// describe the context of screen time.
#[derive(Debug, PartialEq, Clone, Eq, Hash, Default)]
pub enum State {
    /// Active state: user is focused on an application window.
    Active {
        /// The ID of the application that is currently focused.
        app_id: String,
        /// Workspace number where the window is focused (backend-specific).
        ///
        /// May be `None` if the backend does not support workspaces.
        workspace: Option<i32>,
    },
    /// Idle state: user is not interacting with any application.
    ///
    /// This typically occurs when no window is currently in focus or any
    /// other behavior that the backend classifies as an idle state.
    #[default]
    Idle,
}

impl std::fmt::Display for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            State::Active {
                app_id,
                workspace: Some(w),
            } => {
                write!(f, "{app_id} ({w})")
            }

            State::Active {
                app_id,
                workspace: None,
            } => {
                write!(f, "{app_id}")
            }

            State::Idle => {
                write!(f, "idle")
            }
        }
    }
}

/// An abstraction of events from a Wayland compositor.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, PartialEq)]
pub enum Event {
    /// The focus of the window changed.
    ///
    /// - `Some(app_id)` --- focus changed to another window
    /// - `None` --- focus changed to nothing
    ActiveWindowChanged(Option<String>),
    /// The current workspace changed.
    ///
    /// The value is a new workspace ID.
    WorkspaceChanged(i32),
    /// The idle state has changed.
    ///
    /// - `true` --- set the current state to [State::Idle]
    /// - `false` --- remove that state and return to the previous
    Idle(bool),
    /// The current time has changed.
    ///
    /// That event causes an automatic flush. For more information,
    /// see [flushing](manager::SessionManager::flush).
    Tick,
}
