/*
 *  spyland-core — session tracking engine
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

//! [SessionManager] and everything related to it here.

use crate::{Event, Session, State};

/// A trait that abstracts time for testability.
///
/// The [SessionManager] relies on this trait to get the current time,
/// which allows it to work with both real system time and mocked time in tests.
/// This makes the session tracking logic deterministic and testable.
///
/// # Example Implementation
///
/// For production code:
/// ```
/// # use spyland_core::manager::Clock;
/// struct SystemClock;
/// impl Clock for SystemClock {
///     fn now(&self) -> i64 {
///         std::time::SystemTime::now()
///             .duration_since(std::time::UNIX_EPOCH)
///             .unwrap()
///             .as_secs()
///             .try_into()
///             .unwrap()
///     }
/// }
/// ```
///
/// For testing:
/// ```
/// # use spyland_core::manager::Clock;
/// struct MockClock {
///     current_time: i64,
/// }
/// impl Clock for MockClock {
///     fn now(&self) -> i64 {
///         self.current_time
///     }
/// }
/// ```
pub trait Clock {
    /// Returns the current time.
    ///
    /// Should return time as a UNIX timestamp (seconds since epoch),
    /// but it depends on the [Clock] implementation.
    fn now(&self) -> i64;
}

/// Structure that handles [Event]s and manages [Session]s.
pub struct SessionManager<C: Clock> {
    current: Option<Session>,
    workspace: Option<i32>,
    clock: C,
    sessions: Vec<Session>,
    old_session: Option<Session>,
    last_flush: i64,
    config: Configuration,
}

/// The [SessionManager] response.
///
/// It indicates what happens after [handling](SessionManager::handle_event) the [event](Event).
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, PartialEq)]
pub enum Response {
    /// The event was successfully processed with no additional information.
    Handled,
    /// The event was ignored, because something went wrong.
    ///
    /// For more information about the error, see documentation for the function.
    Ignored,

    /// The session was created.
    ///
    /// <div class="warning">
    ///
    /// If you want access to the session that was just created,
    /// don't forget to call [SessionManager::flush].
    ///
    /// </div>
    SessionCreated,
    /// The current session is hidden while idle.
    ///
    /// - `true` --- the current session was saved, and the new idle was created.
    /// - `false` --- the current idle session was ended, and the last session was restored.
    SessionIdled(bool),

    /// The current session saves to the internal session vector.
    /// For more information, see [SessionManager::flush].
    Flushed {
        /// Determines if the manager merged the last session and the current session.
        merged: bool,
    },
}

/// The [SessionManager] configuration. Use it to configure the manager's behavior.
///
/// Enable the `serde` feature to get the serde's serializing and deserializing.
#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct Configuration {
    /// Interval of automatic flushes.
    ///
    /// See about [time abstraction](Clock) and [flushing](SessionManager::flush).
    pub flush_interval: i64,
    /// The list of ignored applications.
    ///
    /// [SessionManager] will ignore applications from this list.
    pub ignored_applications: Vec<String>,
    /// When the ignored application is focused, the [SessionManager] should either
    /// just set the [idle state](State::Idle) or create a blank in the history.
    ///
    /// See [Self::ignored_applications].
    pub ignore_application_idle_behavior: bool,
    /// Minimal session duration.
    ///
    /// [Session]s that have less or equal duration than this value will be filtered out.
    ///
    /// See [time abstraction](Clock).
    pub min_session_duration: i64,
}

impl Default for Configuration {
    fn default() -> Self {
        Configuration {
            flush_interval: 15,
            ignored_applications: Vec::new(),
            ignore_application_idle_behavior: true,
            min_session_duration: 5,
        }
    }
}

impl<C: Clock> SessionManager<C> {
    /// Creates a new instance of [SessionManager].
    ///
    /// # Arguments
    /// - `clock` --- a clock that the manager should use to get the current time.
    pub fn new(clock: C) -> Self {
        Self {
            clock,
            workspace: None,
            old_session: None,
            current: None,
            sessions: Vec::new(),
            last_flush: 0,
            config: Configuration::default(),
        }
    }

    /// Handles the [Event].
    ///
    /// # Arguments
    /// - `event` --- an event to handle
    ///
    /// # Returns
    ///
    /// This function returns [Response], which represents the action that the manager did.
    /// The meaning of different responses varies depending on the event.
    ///
    /// - [Event::ActiveWindowChanged]
    ///     - [Response::SessionCreated]
    ///     - [Response::Ignored] --- the application of the session is hidden by [Configuration].
    /// - [Event::WorkspaceChanged]
    ///     - [Response::Handled] --- the workspace changed successfully (no other responses).
    /// - [Event::Idle]
    ///     - [Response::SessionIdled]
    ///     - [Response::Handled] --- idle session created without idling current session
    ///     - [Response::Ignored] --- the session is already idle/non-idle.
    /// - [Event::Tick]
    ///     - [Response::Handled]
    ///     - [Response::Ignored] --- nothing to flush
    pub fn handle_event(&mut self, event: Event) -> Response {
        let now = self.clock.now();
        match event {
            Event::ActiveWindowChanged(a) => {
                if let Some(ref app_id) = a
                    && self.config.ignored_applications.contains(app_id)
                {
                    self.current = match self.config.ignore_application_idle_behavior {
                        true => Some(Session {
                            start: now,
                            end: now,
                            state: State::Idle,
                        }),
                        false => None,
                    };

                    return Response::Ignored;
                }

                self.current = Some(Session {
                    start: now,
                    end: now,
                    state: match a {
                        Some(app_id) => State::Active {
                            app_id,
                            workspace: self.workspace,
                        },
                        None => State::Idle,
                    },
                });

                Response::SessionCreated
            }
            Event::WorkspaceChanged(id) => {
                self.workspace = Some(id);

                Response::Handled
            }
            Event::Idle(idle) => {
                if idle {
                    let response = if let Some(current) = &mut self.current {
                        if current.state == State::Idle {
                            return Response::Ignored;
                        }

                        current.end = now;
                        self.old_session = Some(current.clone());
                        self.flush();
                        Response::SessionIdled(true)
                    } else {
                        // There is nothing to "idle"
                        Response::Handled
                    };

                    self.current = Some(Session {
                        start: now,
                        end: now,
                        state: State::Idle,
                    });

                    response
                } else {
                    if let Some(current) = &self.current {
                        if current.state != State::Idle {
                            return Response::Ignored;
                        }

                        if let Some(old_session) = &self.old_session {
                            self.current = Some(Session {
                                start: now,
                                end: now,
                                ..old_session.clone()
                            });
                            Response::SessionIdled(false)
                        } else {
                            // There is nothing to "unidle"
                            Response::Handled
                        }
                    } else {
                        Response::Ignored
                    }
                }
            }
            Event::Tick => {
                if let Some(current) = &mut self.current {
                    current.end = now;

                    if now - self.last_flush >= self.config.flush_interval {
                        self.last_flush = now;

                        return self.flush();
                    }
                    Response::Handled
                } else {
                    Response::Ignored
                }
            }
        }
    }

    /// Saves the current session to the internal sessions vector.
    ///
    /// This method persists the current session so it can be retrieved later via [Self::sessions].
    /// It also handles automatic merging of consecutive sessions with identical states.
    ///
    /// # Merging
    ///
    /// To prevent data fragmentation, consecutive sessions with the same [State] are automatically
    /// merged.
    ///
    /// # Duration Filter
    ///
    /// Sessions shorter than [Configuration::min_session_duration] are discarded (not stored).
    /// This prevents noise from brief focus changes. See [Configuration] for details.
    ///
    /// # Returns
    ///
    /// - [Response::Ignored] --- flush did not occur because:
    ///   - Current session is empty
    ///   - Session duration is less than [Configuration::min_session_duration]
    /// - [Response::Flushed] --- flush succeeded with the `merged` field indicating
    ///   whether this session was merged with the previous one
    pub fn flush(&mut self) -> Response {
        if let Some(current) = &mut self.current {
            current.end = self.clock.now();

            if self.config.min_session_duration != 0
                && (current.end - current.start) <= self.config.min_session_duration
            {
                return Response::Ignored;
            }

            if let Some(last) = self.sessions.last_mut()
                && last.state == current.state
            {
                last.end = current.end;
                return Response::Flushed { merged: true };
            }

            self.sessions.push(current.clone());

            Response::Flushed { merged: false }
        } else {
            Response::Ignored
        }
    }

    /// Returns the currently applied [Configuration].
    pub fn config(&self) -> &Configuration {
        &self.config
    }

    /// Sets the current [Configuration] of the manager with an argument `config`.
    pub fn set_config(&mut self, config: Configuration) {
        self.config = config;
    }

    /// Returns all saved sessions.
    ///
    /// This returns a reference to the internal vector of persisted sessions.
    /// To ensure all current activity is included, call [Self::flush]
    /// before this method (unless an automatic flush has just occurred on [Event::Tick]).
    ///
    /// <div class="warning">
    ///
    /// The returned vector only includes sessions that have been flushed.
    /// The currently active session (stored in the manager's internal state)
    /// is not included until [Self::flush] is called.
    ///
    /// </div>
    ///
    /// # Example
    /// ```
    /// use spyland_core::manager::{SessionManager, Clock};
    ///
    /// struct MockClock { time: i64 }
    /// impl Clock for MockClock {
    ///     fn now(&self) -> i64 { self.time }
    /// }
    ///
    /// let mut manager = SessionManager::new(MockClock { time: 0 });
    /// manager.flush();
    ///
    /// let sessions = manager.sessions();
    /// assert!(sessions.len() >= 0);
    /// ```
    pub fn sessions(&self) -> &Vec<Session> {
        &self.sessions
    }
}
