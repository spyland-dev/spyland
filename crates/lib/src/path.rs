/*
 *  spyland-lib — public library API for accessing spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

//! A module to get spyland [database](get_database_path) and [socket](get_socket_path) paths.
//! There are also safe versions that verify that the path is usable.

use std::env;
use std::fs;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Error, Debug)]
/// Errors returned while resolving or preparing spyland file paths.
pub enum PathError {
    #[error("could not resolve a path from the environment: {source}")]
    /// A required environment variable was missing or contained a non-Unicode value.
    NoEnvVariables {
        /// The environment-variable lookup error.
        #[from]
        source: env::VarError,
    },

    #[error("filesystem operation failed: '{source}'")]
    /// A filesystem operation needed to prepare a path failed.
    IoOperationFailed {
        /// The filesystem error that caused the failure.
        #[from]
        source: std::io::Error,
    },
}

type Result = std::result::Result<PathBuf, PathError>;

/// Returns the path to the spyland database.
///
/// Available pathes:
/// - `$SPYLAND_DATABASE`
/// - `$XDG_STATE_HOME/spyland/sessions.sqlite`
/// - `$HOME/.local/state/spyland/sessions.sqlite`.
///
/// # Errors
/// Returns [`PathError::NoEnvVariables`] if all environment variables fail to lookup.
pub fn get_database_path() -> Result {
    let path = match env::var("SPYLAND_DATABASE") {
        Ok(file) => PathBuf::from(file),
        Err(_) => match env::var("XDG_STATE_HOME") {
            Ok(dir) => PathBuf::from(dir),
            Err(_) => {
                let home = env::var("HOME")?;
                PathBuf::from(home).join(".local/state/")
            }
        }
        .join("spyland/sessions.sqlite"),
    };

    Ok(path)
}

/// Returns and ensures that the path exists.
///
/// Available pathes:
/// - `$SPYLAND_DATABASE`
/// - `$XDG_STATE_HOME/spyland/sessions.sqlite`
/// - `$HOME/.local/state/spyland/sessions.sqlite`.
///
/// <div class="warning">
/// But it doesn't make sure the file exists, because sqlite will automatically create the file if it needs to.
/// </div>
///
/// # Errors
///
/// Returns [`PathError::NoEnvVariables`] if all environment variables fail to lookup (same
/// behavior as the [`get_database_path`]). It tries to create a parent directory if it doesn't
/// exist, and if it fails, then return [`PathError::IoOperationFailed`].
pub fn ensure_database_path() -> Result {
    let path = get_database_path()?;

    if let Some(parent) = path.parent()
        && !parent.exists()
    {
        fs::create_dir_all(parent)?;
    }

    Ok(path)
}

/// Returns the path to the spyland socket.
///
/// Available pathes:
/// - `$SPYLAND_SOCKET`
/// - `$XDG_RUNTIME_DIR/spyland.sock`
///
/// # Errors
/// Returns [`PathError::NoEnvVariables`] if all environment variables fail to lookup.
pub fn get_socket_path() -> Result {
    let path = match env::var("SPYLAND_SOCKET") {
        Ok(file) => PathBuf::from(file),
        Err(_) => PathBuf::from(env::var("XDG_RUNTIME_DIR")?).join("spyland.sock"),
    };

    Ok(path)
}

/// Returns the socket path and ensures that it is not already occupied.
///
/// Available pathes:
/// - `$SPYLAND_SOCKET`
/// - `$XDG_RUNTIME_DIR/spyland.sock`
///
/// <div class="warning">
/// If the socket already exists, it will be removed!
/// Use carefully so as not to interfere with the running daemon.
/// </div>
///
/// # Errors
///
/// Returns [`PathError::NoEnvVariables`] if all environment variables fail to lookup (same
/// behavior as the [`get_socket_path`]). It tries to create a parent directory if it doesn't exist
/// and tries to remove the socket if it already exists, and if anything above fails,
/// then returns [`PathError::IoOperationFailed`].
pub fn ensure_socket_path() -> Result {
    let path = get_socket_path()?;

    if let Some(parent) = path.parent()
        && !parent.exists()
    {
        fs::create_dir_all(parent)?;
    }

    if path.exists() {
        fs::remove_file(&path)?;
    }

    Ok(path)
}

/// Returns the configuration path.
///
/// Available pathes:
/// - `$SPYLAND_CONFIG`
/// - `/etc/spyland.toml`
/// - `$XDG_CONFIG_HOME/spyland/config.toml`
/// - `$HOME/.config/spyland/config.toml`
///
/// # Errors
///
/// Returns [`PathError::NoEnvVariables`] if system path (`/etc/spyland.toml`) do not exist and
/// all environment variables fail to lookup.
pub fn get_config_path() -> Result {
    let config_file = match env::var("SPYLAND_CONFIG") {
        Ok(file) => PathBuf::from(file),
        Err(_) => {
            let system_config = PathBuf::from("/etc/spyland.toml");
            if system_config.exists() {
                system_config
            } else {
                match env::var("XDG_CONFIG_HOME") {
                    Ok(p) => PathBuf::from(p),
                    Err(_) => {
                        let home = env::var("HOME")?;
                        PathBuf::from(home).join(".config/")
                    }
                }
                .join("spyland/config.toml")
            }
        }
    };

    Ok(config_file)
}

/// Returns and ensures that the configuration file exists.
///
/// Available pathes:
/// - `$SPYLAND_CONFIG`
/// - `/etc/spyland.toml` (never creates)
/// - `$XDG_CONFIG_HOME/spyland/config.toml`
/// - `$HOME/.config/spyland/config.toml`
///
/// # Errors
///
/// Returns [`PathError::NoEnvVariables`] if system path (`/etc/spyland.toml`) do not exist and
/// all environment variables fail to lookup. It tries to create a parent directory if it doesn't
/// exist and tries to create a configuration file, and if anything above fails,
/// then returns [`PathError::IoOperationFailed`].
pub fn ensure_config_path() -> Result {
    let path = get_config_path()?;

    if let Some(parent) = path.parent()
        && !parent.exists()
    {
        fs::create_dir_all(parent)?;
    }

    if !path.exists() {
        fs::File::create(&path)?;
    }

    Ok(path)
}
