/*
 *  spyland-lib — public library API for accessing spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Module `config` is a small utility module to comfortably manage multiple sections in one main
//! spyland configuration file.
//!
//! Use this module if you build an official spyland software or a compositor backend.

use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fs;
use std::path::PathBuf;
use thiserror::Error;
use toml::Value;

/// A really simple trait that represents your section in spyland's configuration. Use it as your
/// (de)serializable configuration. It requires implementing
/// [`Serialize`], [`DeserializeOwned`], and [`Default`].
pub trait ConfigSection: Serialize + DeserializeOwned + Default {
    /// That constant represents your section's name. Typically
    /// you should use `backend.compositor-name`. If you build something different,
    /// consider using your own configuration.
    const SECTION: &'static str;
}

#[derive(Error, Debug)]
/// Errors returned while reading, updating, or saving spyland configuration.
pub enum ConfigError {
    #[error("{source}")]
    /// An underlying filesystem operation failed.
    IoOperationFailed {
        /// The filesystem error that caused the failure.
        #[from]
        source: std::io::Error,
    },

    #[error("failed to serialize content: '{source}'")]
    /// A configuration value could not be serialized to TOML.
    TomlSerializationError {
        /// The TOML serialization error that caused the failure.
        #[from]
        source: toml::ser::Error,
    },
    #[error("failed to deserialize content: '{source}'")]
    /// Configuration content could not be parsed or deserialized from TOML.
    TomlDeserializationError {
        /// The TOML deserialization error that caused the failure.
        #[from]
        source: toml::de::Error,
    },

    /// A parent value for the requested dotted section name is not a TOML table.
    #[error("config section '{section}' is not a table")]
    ValueTypeWrongAssuming {
        /// The requested dotted section name.
        section: String,
    },

    #[cfg(feature = "path")]
    #[error("failed to resolve path: '{source}'")]
    /// The default configuration path could not be resolved or prepared.
    PathResolvingError {
        /// The path error that caused the failure.
        #[from]
        source: crate::path::PathError,
    },
}

type Result<T> = std::result::Result<T, ConfigError>;

/// A wrapper for the main spyland configuration file, used for convenient handling of multiple sections.
pub struct ConfigFile {
    value: toml::Value,
    path: PathBuf,
}

impl ConfigFile {
    /// Creates a new instance of [`ConfigFile`].
    ///
    /// # Arguments
    /// - `path` --- target config path
    ///
    /// # Errors
    ///
    /// A [`ConfigError::IoOperationFailed`] is returned when reading a file fails. When it fails
    /// to deserialize, it returns [`ConfigError::TomlDeserializationError`].
    pub fn new(path: PathBuf) -> Result<Self> {
        let value = toml::from_str(&fs::read_to_string(&path)?)?;
        Ok(Self { path, value })
    }

    #[cfg(feature = "path")]
    /// Opens the config file by using [`crate::path::ensure_config_path`].
    ///
    /// # Errors
    ///
    /// A [`ConfigError::IoOperationFailed`] is returned when reading a file fails. When it fails
    /// to deserialize, it returns [`ConfigError::TomlDeserializationError`]. It may return
    /// [`ConfigError::PathResolvingError`] if [`crate::path::ensure_config_path`] fails.
    pub fn open_default() -> Result<Self> {
        Self::new(crate::path::ensure_config_path()?)
    }

    /// Updates the current value by reading the config file.
    ///
    /// # Errors
    ///
    /// A [`ConfigError::IoOperationFailed`] is returned when reading a file fails. When it fails
    /// to deserialize, it returns [`ConfigError::TomlDeserializationError`].
    pub fn load(&mut self) -> Result<()> {
        self.value = toml::from_str(&fs::read_to_string(&self.path)?)?;

        Ok(())
    }

    /// Saves the current value into the config file.
    ///
    /// # Errors
    ///
    /// A [`ConfigError::IoOperationFailed`] is returned when writing in a file fails. When it fails
    /// to serialize, it returns [`ConfigError::TomlSerializationError`].
    pub fn save(&self) -> Result<()> {
        fs::write(&self.path, toml::to_string(&self.value)?)?;

        Ok(())
    }

    /// Gets the section by its name from a config. If possible, prefer implementing [`ConfigSection`]
    /// on your type and using [`Self::get_section`].
    ///
    /// # Errors
    ///
    /// If deserializing the [value](toml::value::Value) into the `T` fails,
    /// then it returns [`ConfigError::TomlDeserializationError`].
    pub fn get_section_by_name<T>(&self, name: &str) -> Result<T>
    where
        T: DeserializeOwned + Default,
    {
        let mut value = &self.value;

        for part in name.split('.') {
            match value.get(part) {
                Some(section) => value = section,
                None => return Ok(T::default()),
            }
        }

        Ok(value.clone().try_into()?)
    }

    /// Gets the [section](ConfigSection) from a config.
    ///
    /// # Errors
    ///
    /// If deserializing the [value](toml::value::Value) into the `T` fails,
    /// then it returns [`ConfigError::TomlDeserializationError`].
    pub fn get_section<T>(&self) -> Result<T>
    where
        T: ConfigSection,
    {
        self.get_section_by_name(T::SECTION)
    }

    /// Overwrites the section by its name with the one you provide. If possible, prefer
    /// implementing [`ConfigSection`] on your type and using [`Self::set_section`].
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::ValueTypeWrongAssuming`] if the section `name` is not a table. If
    /// the `T` section fails to serialize, the function returns [`ConfigError::TomlSerializationError`].
    pub fn set_section_by_name<T>(&mut self, name: &str, section: T) -> Result<()>
    where
        T: Serialize,
    {
        let value = Value::try_from(section)?;

        let mut current = &mut self.value;

        let mut parts = name.split('.').peekable();

        while let Some(part) = parts.next() {
            if parts.peek().is_some() {
                current = current
                    .as_table_mut()
                    .ok_or_else(|| ConfigError::ValueTypeWrongAssuming {
                        section: name.to_string(),
                    })?
                    .entry(part)
                    .or_insert_with(|| Value::Table(Default::default()));
            } else {
                current
                    .as_table_mut()
                    .ok_or_else(|| ConfigError::ValueTypeWrongAssuming {
                        section: name.to_string(),
                    })?
                    .insert(part.to_string(), value.clone());
            }
        }

        Ok(())
    }

    /// Overwrites the [section](ConfigSection) with the one you provide.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::ValueTypeWrongAssuming`] if the section `name` is not a table. If
    /// the `T` section fails to serialize, the function returns [`ConfigError::TomlSerializationError`].
    pub fn set_section<T>(&mut self, section: T) -> Result<()>
    where
        T: ConfigSection,
    {
        self.set_section_by_name(T::SECTION, section)
    }
}
