/*
 *  spyland-lib — public library API for accessing spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Module for communication between server (daemon) and clients (backends).
//!
//! Also, see protocol guidelines in the [`protocol`] module.
//!
//! # For clients
//!
//! To connect to the daemon, you should create an [IpcClient] instance (most conveniently via
//! [`IpcClient::open_default`] if you enabled the `path` feature). Next, you need to handshake with
//! the daemon using [`IpcClient::send`] with [`Request::Handshake`]. Only after a handshake, as a
//! backend, can you send [events](spyland_core::Event).
//!
//! At this moment there is no point in connecting to the daemon if you are not a backend.
//!
//! # For server
//!
//! Bind a new socket using [IpcServer]. Now you, as a daemon, need to [accept](IpcServer::accept)
//! [connections](IpcConnection), and next listen for those [IpcConnection]s.

use self::protocol::{Request, Response};
use std::{
    io::BufReader,
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    time::Duration,
};
use thiserror::Error;

pub mod protocol;

#[cfg(feature = "async-ipc")]
mod tokio;
#[cfg(feature = "async-ipc")]
pub use tokio::*;

#[derive(Error, Debug)]
/// Errors returned by IPC clients, servers, and protocol operations.
pub enum IpcError {
    #[error("{source}")]
    /// An underlying Unix socket I/O operation failed.
    IoOperationFailed {
        /// The I/O error that caused the failure.
        #[from]
        source: std::io::Error,
    },

    #[error("serde_json returned an error: '{source}'")]
    /// A protocol message could not be serialized or deserialized as JSON.
    SerdeJsonError {
        /// The JSON error that caused the failure.
        #[from]
        source: serde_json::Error,
    },

    #[cfg(feature = "path")]
    #[error("failed to resolve path: '{source}'")]
    /// The default socket path could not be resolved or prepared.
    PathResolvingError {
        /// The path error that caused the failure.
        #[from]
        source: crate::path::PathError,
    },

    /// Ping reached the duration deadline.
    #[error("ping reached timeout")]
    PingTimeout,
}

type Result<T> = std::result::Result<T, IpcError>;

/// Simple IPC server.
/// [Accepts](`Self::accept`) [`IpcConnection`]s.
/// Should only be using in the daemon.
pub struct IpcServer {
    listener: UnixListener,
}

impl IpcServer {
    /// Creates new instance of [`IpcServer`]. Binds `path` as a socket.
    ///
    /// # Errors
    /// May return [`IpcError::IoOperationFailed`] if socket binding fails.
    pub fn new(path: PathBuf) -> Result<Self> {
        let listener = UnixListener::bind(path)?;

        Ok(Self { listener })
    }

    #[cfg(feature = "path")]
    /// Creates new instance of [`IpcServer`].
    /// Uses [`crate::path::ensure_socket_path`] to get path.
    ///
    /// <div class="warning">
    /// If the socket already exists, it will be removed!
    /// Use carefully so as not to interfere with the running daemon.
    /// </div>
    ///
    /// # Errors
    ///
    /// May return [`IpcError::IoOperationFailed`] if socket binding fails or
    /// [`IpcError::PathResolvingError`] if [`crate::path::ensure_socket_path`] fails.
    pub fn open_default() -> Result<Self> {
        Self::new(crate::path::ensure_socket_path()?)
    }

    /// Accepts a new connection to server socket.
    ///
    /// <div class="warning">That will block this thread until socket gets a client!</div>
    ///
    /// See [`UnixListener::accept`].
    ///
    /// # Errors
    /// May return [`IpcError::IoOperationFailed`] if accepting the connection will fail.
    pub fn accept(&mut self) -> Result<IpcConnection> {
        let (stream, _addr) = self.listener.accept()?;

        Ok(IpcConnection {
            reader: BufReader::new(stream),
        })
    }
}

/// A connection to the [`IpcServer`].
pub struct IpcConnection {
    reader: BufReader<UnixStream>,
}

impl IpcConnection {
    /// Sends a [`Response`] to the stream.
    ///
    /// # Errors
    ///
    /// Returns an error if either [`serde_json`] serializing ([`crate::ipc::IpcError::SerdeJsonError`])
    /// or writing into the stream ([`crate::ipc::IpcError::IoOperationFailed`]) fails.
    pub fn send(&self, response: Response) -> Result<()> {
        protocol::send(self.reader.get_ref(), response)
    }

    /// Reads a [`Request`] from the stream.
    ///
    /// # Errors
    ///
    /// Returns an error if either [`serde_json`] deserializing
    /// ([`crate::ipc::IpcError::SerdeJsonError`]) or reading from the stream
    /// ([`crate::ipc::IpcError::IoOperationFailed`]) fails.
    pub fn read(&mut self) -> Result<Request> {
        protocol::read(&mut self.reader)
    }

    /// Returns [`UnixStream`] of this client.
    pub fn stream(&self) -> &UnixStream {
        self.reader.get_ref()
    }
}

/// Simple IPC client.
/// [Sends](IpcClient::send) [`Request`]s, [Reads](IpcClient::read) [`Response`]s.
pub struct IpcClient {
    reader: BufReader<UnixStream>,
}

impl IpcClient {
    /// Creates new instance of [`IpcClient`]. Connects to socket by path `path`.
    ///
    /// # Errors
    /// May return [`IpcError::IoOperationFailed`] if connecting to the socket failed.
    pub fn new(path: PathBuf) -> Result<Self> {
        Ok(Self {
            reader: BufReader::new(UnixStream::connect(path)?),
        })
    }

    #[cfg(feature = "path")]
    /// Creates new instance of [`IpcClient`].
    /// Connects to socket by path from [`crate::path::get_socket_path`].
    ///
    /// # Errors
    ///
    /// May return [`IpcError::IoOperationFailed`] if connecting to the socket or
    /// [`IpcError::PathResolvingError`] if [`crate::path::get_socket_path`] fails.
    pub fn open_default() -> Result<Self> {
        Self::new(crate::path::get_socket_path()?)
    }

    /// Returns [`UnixStream`] of this client.
    pub fn stream(&self) -> &UnixStream {
        self.reader.get_ref()
    }

    /// Sends a [`Request`] to the stream.
    ///
    /// # Errors
    ///
    /// Returns an error if either [`serde_json`] serializing ([`crate::ipc::IpcError::SerdeJsonError`])
    /// or writing into the stream ([`crate::ipc::IpcError::IoOperationFailed`]) fails.
    pub fn send(&mut self, request: Request) -> Result<()> {
        protocol::send(self.reader.get_ref(), request)
    }

    /// Reads a [`Response`] to the stream.
    ///
    /// # Errors
    ///
    /// Returns an error if either [`serde_json`] deserializing
    /// ([`crate::ipc::IpcError::SerdeJsonError`]) or reading from the stream
    /// ([`crate::ipc::IpcError::IoOperationFailed`]) fails.
    pub fn read(&mut self) -> Result<Response> {
        protocol::read(&mut self.reader)
    }

    /// Sends a [`Request`], and waiting for [`Response`].
    ///
    /// # Errors
    ///
    /// Returns an error if either [`serde_json`] is serializing/deserializing
    /// ([`crate::ipc::IpcError::SerdeJsonError`]) or writing to/reading from the stream
    /// ([`crate::ipc::IpcError::IoOperationFailed`]) fails.
    pub fn send_with_response(&mut self, request: Request) -> Result<Response> {
        self.send(request)?;
        self.read()
    }

    /// Tries to ping server within two seconds. If you want change timeout
    /// see [`Self::ping_with_timeout`].
    ///
    /// # Example
    /// ```no_run
    /// use spyland_lib::ipc::IpcClient;
    ///
    /// # fn main() -> Result<(), spyland_lib::ipc::IpcError> {
    /// let mut client = IpcClient::new("/path/to/socket.sock".into())?;
    ///
    /// if let Ok(true) = client.ping() {
    ///     println!("Server pings successfully.");
    /// } else {
    ///     eprintln!("Some error has occurred.");
    /// };
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Returns
    ///
    /// The function returns [`bool`], which is a comparison of the given response and
    /// [`Response::Pong`]. If they do not match, it returns `false`.
    ///
    /// # Errors
    ///
    /// Returns an error if either [`serde_json`] is serializing/deserializing
    /// ([`IpcError::SerdeJsonError`]) or writing to/reading from the stream
    /// ([`IpcError::IoOperationFailed`]) fails. Also may return [`IpcError::PingTimeout`]
    /// if read fails to complete in time.
    pub fn ping(&mut self) -> Result<bool> {
        self.ping_with_timeout(Duration::from_secs(2))
    }

    /// Tries to ping the server within the specified timeout.
    ///
    /// # Example
    /// ```no_run
    /// use std::time::Duration;
    /// use spyland_lib::ipc::IpcClient;
    ///
    /// # fn main() -> Result<(), spyland_lib::ipc::IpcError> {
    /// let mut client = IpcClient::new("/path/to/socket.sock".into())?;
    ///
    /// if let Ok(true) = client.ping_with_timeout(Duration::from_secs(1)) {
    ///     println!("Server pings successfully.");
    /// } else {
    ///     eprintln!("Some error has occurred.");
    /// };
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Returns
    ///
    /// The function returns [`bool`], which is a comparison of the given response and
    /// [`Response::Pong`]. If they do not match, it returns `false`.
    ///
    /// # Errors
    ///
    /// Returns an error if either [`serde_json`] is serializing/deserializing
    /// ([`IpcError::SerdeJsonError`]) or writing to/reading from the stream
    /// ([`IpcError::IoOperationFailed`]) fails. Also may return [`IpcError::PingTimeout`]
    /// if read fails to complete in time.
    pub fn ping_with_timeout(&mut self, timeout: Duration) -> Result<bool> {
        self.send(Request::Ping)?;

        let previous = self.stream().read_timeout()?;
        self.stream().set_read_timeout(Some(timeout))?;

        let result = self.read();

        self.stream().set_read_timeout(previous)?;

        use std::io::ErrorKind;
        match result {
            Ok(response) => Ok(response == Response::Pong),
            Err(IpcError::IoOperationFailed { source })
                if matches!(source.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) =>
            {
                Err(IpcError::PingTimeout)
            }
            Err(error) => Err(error),
        }
    }
}
