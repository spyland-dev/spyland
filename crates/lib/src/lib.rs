/*
 *  spyland-lib — public library API for accessing spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Public library API for spyland.
//!
//! # What is it?
//!
//! spyland is a project for tracking screen time on different Wayland compositors.
//! This is the library for accessing its data and components.
//!
//! # Features
//!
//! This crate has multiple features for different tasks that you need for spyland. Usually a
//! feature enables the module of the same name. By default, enabled three
//! of them: [`db`], [`ipc`], and [`path`].
//!
//! - `db` --- access session database
//! - `ipc` --- communicate with daemon
//! - `async-ipc`--- enables async structures for the `ipc` module
//! - `path` --- fetching available paths for spyland's files
//! - `config` --- manage multiple config sections (read its docs before use)

#![deny(missing_docs)]
#![deny(rustdoc::broken_intra_doc_links)]

#[cfg(feature = "config")]
pub mod config;
#[cfg(feature = "db")]
pub mod db;
#[cfg(feature = "ipc")]
pub mod ipc;
#[cfg(feature = "path")]
pub mod path;

#[cfg(not(any(feature = "db", feature = "ipc", feature = "path", feature = "config",)))]
compile_error!(
    "spyland-lib requires at least one feature to be enabled. Without any features,
     this is literally an empty crate. You may have done it by accident."
);
