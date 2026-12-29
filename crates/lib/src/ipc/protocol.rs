/*
 *  spyland-lib — public library API for accessing spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

//! This module defines IPC protocol guidelines for communication using spyland socket.
//!
//! # How communication works
//!
//! The [daemon](super::IpcServer) binds a Unix socket (usually at something like
//! `/run/user/1000/spyland.sock`). Then the [client](super::IpcClient) is connecting to
//! that socket. Daemon [accepts](super::IpcServer::accept) and receives an
//! [connection](super::IpcConnection).
//!
//! They are messaging each other via [Request]s (by the client) and [Response]s (by the server),
//! [serializing it in JSON](serde_json) within a single line.
//! Each new line represents another message.
//!
//! The connection is one-sided. Only the client can start an IPC conversation by sending the
//! message first. The server can only [respond](Response).

use super::Result;
use std::io::{BufRead, Read, Write};
use std::os::unix::net::UnixStream;

use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// A protocol version.
///
/// Used in [handshake](Request::Handshake) between backend and the daemon.
pub const VERSION: u32 = 1;

/// Max approvable message size to [read].
pub const MAX_MESSAGE_SIZE: u64 = 64 * 1024;

/// Request from the client.
///
/// Uses to request action for the server.
#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum Request {
    /// A simple request that means checking the connection.
    Ping,

    /// A request to register the current connection as a backend.
    ///
    /// This request should only be used by backends when they connect to the server.
    /// Handshake grants only one permission, which is sending [`Request::Event`].
    Handshake {
        /// Backend protocol version.
        protocol_version: u32,
        /// Name of the backend.
        backend_name: String,
    },

    /// An event received from the backend.
    ///
    /// You cannot use this request until you register as a backend, using [`Request::Handshake`].
    /// Otherwise you will be responded with [`ServerError::UnregisteredClient`].
    Event(spyland_core::Event),

    /// Request the current status of the server.
    Status,
}

/// Response from the server.
#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum Response {
    /// A simple response that means connection is works.
    Pong,

    /// The server accepted the backend connection and successfully registered it.
    HandshakeSuccessful,

    /// A [spyland_core::manager::SessionManager] response received as an answer to [Request::Event].
    EventResponse(spyland_core::manager::Response),

    /// An error happend.
    Error(ServerError),

    /// The current state of the server and current connection.
    Status(ServerStatus),
}

/// The server returns an error if something is wrong with the client or with the server itself.
#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum ServerError {
    /// The client has a version that is incompatible with the server.
    ClientIncompability,
    /// An attempt to perform a [handshake](Request::Handshake) again.
    ReperformHandshake,
    /// The client has not performed the [handshake](Request::Handshake) required to send such [Request]s.
    UnregisteredClient,
}

/// The server's current status.
///
/// You can request it by using [`Request::Status`], which the server
/// should respond with [`Response::Status`] containing this structure.
#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct ServerStatus {
    /// A Unix timestamp (in seconds) representing the time since the server started.
    ///
    /// Note that the spyland daemon actually returns the time at the moment of its own
    /// initialization, rather than when it started.
    pub up_since: i64,
    /// The milliseconds of when the last tick occurred.
    ///
    /// It will be `None` if any tick has never happened yet. Every tick at this
    /// moment should happen every 1 second.
    pub last_tick_ago: Option<u64>,
    /// The number of the current connected authorized connections.
    ///
    /// The authorized or registered connection means it sent [`Request::Handshake`] and returned
    /// from the server agreement that is [`Response::HandshakeSuccessful`].
    pub authorized_connections: u8,
    /// The server identifier that contains its name and version.
    ///
    /// For the spyland's daemon, it should be like `spylandd 0.9.0`.
    pub identifier: String,
    /// The server's protocol version.
    pub protocol_version: u32,
}

/// Low-level function, used to send `serializable` to `stream`.
///
/// # Arguments
///
/// - `stream` --- stream to send
/// - `serializable` --- data for send
///
/// # Errors
///
/// Returns an error if either [`serde_json`] serializing ([`crate::ipc::IpcError::SerdeJsonError`])
/// or writing into the stream ([`crate::ipc::IpcError::IoOperationFailed`]) fails.
pub fn send<T: Serialize>(mut stream: &UnixStream, serializable: T) -> Result<()> {
    let json = serde_json::to_string(&serializable)?;
    writeln!(stream, "{json}")?;
    Ok(())
}

/// Low-level function, used to read `T` from a buffered stream.
///
/// # Arguments
/// - `reader` --- buffered stream to read from; reuse it for subsequent messages
///
/// # Errors
///
/// Returns an error if either [`serde_json`] deserializing
/// ([`crate::ipc::IpcError::SerdeJsonError`]) or reading from the stream
/// ([`crate::ipc::IpcError::IoOperationFailed`]) fails.
pub fn read<T: DeserializeOwned>(reader: &mut impl BufRead) -> Result<T> {
    let mut json = String::new();
    reader.take(MAX_MESSAGE_SIZE).read_line(&mut json)?;

    let deserializable: T = serde_json::from_str(&json)?;

    Ok(deserializable)
}

#[cfg(test)]
mod tests {
    use super::{Request, Response, read, send};
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    #[test]
    fn read_request_test() {
        let (mut writer, stream) = UnixStream::pair().expect("Failed to create socket pair");
        writer
            .write_all(b"\"Ping\"\n")
            .expect("Failed to write request");

        let mut reader = BufReader::new(stream);
        let request = read::<Request>(&mut reader).expect("Failed to read request");

        assert_eq!(request, Request::Ping);
    }

    #[test]
    fn send_response_test() {
        let (stream, peer) = UnixStream::pair().expect("Failed to create socket pair");

        send(&stream, Response::Pong).expect("Failed to send response");

        let mut reader = BufReader::new(peer);
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .expect("Failed to read response");

        assert_eq!(line, "\"Pong\"\n");
    }

    #[test]
    fn buffered_messages_test() {
        let (stream, peer) = UnixStream::pair().expect("Failed to create socket pair");

        for _ in 0..3 {
            send(&stream, Request::Ping).expect("Failed to send request");
        }

        let mut reader = BufReader::new(peer);

        for _ in 0..3 {
            let request = read(&mut reader).expect("Failed to read request");

            assert_eq!(Request::Ping, request);
        }
    }
}
