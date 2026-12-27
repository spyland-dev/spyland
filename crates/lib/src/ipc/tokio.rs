/*
 *  spyland-lib — public library API for accessing spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

use super::{Request, Response, Result};
use crate::ipc::protocol::MAX_MESSAGE_SIZE;
use serde::{Serialize, de::DeserializeOwned};
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::time::{Duration, timeout};

async fn send<T: Serialize>(stream: &mut UnixStream, serializable: T) -> Result<()> {
    let mut json = serde_json::to_vec(&serializable)?;
    json.push(b'\n');

    stream.write_all(&json).await?;

    Ok(())
}

async fn read<T: DeserializeOwned>(reader: &mut BufReader<UnixStream>) -> Result<T> {
    let mut json = String::new();

    reader.take(MAX_MESSAGE_SIZE).read_line(&mut json).await?;

    let deserializable: T = serde_json::from_str(&json)?;

    Ok(deserializable)
}

/// Asynchronous Unix-domain socket server for IPC clients.
///
/// Use [`accept`](Self::accept) to wait for a client and obtain an
/// [`AsyncIpcConnection`] for exchanging protocol messages.
pub struct AsyncIpcServer {
    listener: UnixListener,
}

impl AsyncIpcServer {
    /// Binds a server socket at `path`.
    ///
    /// This does not create the parent directory or remove an existing socket.
    ///
    /// # Errors
    ///
    /// Returns [`IpcError::IoOperationFailed`](super::IpcError::IoOperationFailed)
    /// if binding the socket fails.
    pub fn new(path: PathBuf) -> Result<Self> {
        let listener = UnixListener::bind(path)?;

        Ok(Self { listener })
    }

    #[cfg(feature = "path")]
    /// Binds a server socket at the default path.
    ///
    /// Resolves and prepares the path with [`crate::path::ensure_socket_path`].
    /// If a socket already exists at that path, it is removed before binding;
    /// use this method carefully so as not to interfere with a running daemon.
    ///
    /// # Errors
    ///
    /// Returns [`IpcError::IoOperationFailed`](super::IpcError::IoOperationFailed)
    /// if binding fails, or [`IpcError::PathResolvingError`](super::IpcError::PathResolvingError)
    /// if resolving or preparing the default path fails.
    pub fn open_default() -> Result<Self> {
        Self::new(crate::path::ensure_socket_path()?)
    }

    /// Waits for a client to connect and returns its IPC connection.
    ///
    /// Unlike the synchronous [`super::IpcServer::accept`], this method waits
    /// asynchronously and does not block the executor thread.
    ///
    /// # Errors
    ///
    /// Returns [`IpcError::IoOperationFailed`](super::IpcError::IoOperationFailed)
    /// if accepting a connection fails.
    pub async fn accept(&self) -> Result<AsyncIpcConnection> {
        let (stream, _addr) = self.listener.accept().await?;

        Ok(AsyncIpcConnection {
            reader: BufReader::new(stream),
        })
    }
}

/// An asynchronous IPC connection accepted by [`AsyncIpcServer`].
///
/// The connection receives [`Request`]s and sends [`Response`]s using the
/// line-oriented JSON protocol.
pub struct AsyncIpcConnection {
    reader: BufReader<UnixStream>,
}

impl AsyncIpcConnection {
    /// Sends a [`Response`] to the connected client.
    ///
    /// # Errors
    ///
    /// Returns [`IpcError::SerdeJsonError`](super::IpcError::SerdeJsonError)
    /// if serialization fails, or [`IpcError::IoOperationFailed`](super::IpcError::IoOperationFailed)
    /// if writing to the socket fails.
    pub async fn send(&mut self, response: Response) -> Result<()> {
        send(self.reader.get_mut(), response).await
    }

    /// Reads the next [`Request`] from the connected client.
    ///
    /// # Errors
    ///
    /// Returns [`IpcError::SerdeJsonError`](super::IpcError::SerdeJsonError)
    /// if the received message is not valid JSON, or
    /// [`IpcError::IoOperationFailed`](super::IpcError::IoOperationFailed)
    /// if reading from the socket fails.
    pub async fn read(&mut self) -> Result<Request> {
        read(&mut self.reader).await
    }

    /// Returns the underlying Tokio Unix stream.
    ///
    /// Use this when lower-level socket access is required.
    pub fn stream(&self) -> &UnixStream {
        self.reader.get_ref()
    }
}

/// An asynchronous client for communicating with the Spyland daemon.
///
/// The client can send [`Request`]s and read [`Response`]s over a Unix-domain
/// socket.
pub struct AsyncIpcClient {
    reader: BufReader<UnixStream>,
}

impl AsyncIpcClient {
    /// Connects to a daemon socket at `path`.
    ///
    /// # Errors
    ///
    /// Returns [`IpcError::IoOperationFailed`](super::IpcError::IoOperationFailed)
    /// if connecting to the socket fails.
    pub async fn new(path: PathBuf) -> Result<Self> {
        Ok(Self {
            reader: BufReader::new(UnixStream::connect(path).await?),
        })
    }

    #[cfg(feature = "path")]
    /// Connects to the daemon socket at the default path.
    ///
    /// Resolves the path with [`crate::path::get_socket_path`].
    ///
    /// # Errors
    ///
    /// Returns [`IpcError::IoOperationFailed`](super::IpcError::IoOperationFailed)
    /// if connecting fails, or [`IpcError::PathResolvingError`](super::IpcError::PathResolvingError)
    /// if resolving the default path fails.
    pub async fn open_default() -> Result<Self> {
        Self::new(crate::path::get_socket_path()?).await
    }

    /// Returns the underlying Tokio Unix stream.
    ///
    /// Use this when lower-level socket access is required.
    pub fn stream(&self) -> &UnixStream {
        self.reader.get_ref()
    }

    /// Sends a [`Request`] to the daemon.
    ///
    /// # Errors
    ///
    /// Returns [`IpcError::SerdeJsonError`](super::IpcError::SerdeJsonError)
    /// if serialization fails, or [`IpcError::IoOperationFailed`](super::IpcError::IoOperationFailed)
    /// if writing to the socket fails.
    pub async fn send(&mut self, request: Request) -> Result<()> {
        send(self.reader.get_mut(), request).await
    }

    /// Reads the next [`Response`] from the daemon.
    ///
    /// # Errors
    ///
    /// Returns [`IpcError::SerdeJsonError`](super::IpcError::SerdeJsonError)
    /// if the received message is not valid JSON, or
    /// [`IpcError::IoOperationFailed`](super::IpcError::IoOperationFailed)
    /// if reading from the socket fails.
    pub async fn read(&mut self) -> Result<Response> {
        read(&mut self.reader).await
    }

    /// Sends a [`Request`] and waits for its [`Response`].
    ///
    /// # Errors
    ///
    /// Returns an error if sending the request or reading the response fails.
    pub async fn send_with_response(&mut self, request: Request) -> Result<Response> {
        self.send(request).await?;
        self.read().await
    }

    /// Tries to ping a server within two seconds timeout.
    ///
    /// # Returns
    ///
    /// The function returns [`bool`], which is a comparison of the given response and
    /// [`Response::Pong`]. If they do not match, it returns `false`.
    ///
    /// # Errors
    ///
    /// Returns an error if sending the ping or reading the response fails.
    pub async fn ping(&mut self) -> Result<bool> {
        self.ping_with_timeout(Duration::from_secs(2)).await
    }

    /// Tries to ping a server within specified timeout.
    ///
    /// # Returns
    ///
    /// The function returns [`bool`], which is a comparison of the given response and
    /// [`Response::Pong`]. If they do not match, it returns `false`.
    ///
    /// # Errors
    ///
    /// Returns an error if sending the ping or reading the response fails.
    pub async fn ping_with_timeout(&mut self, duration: Duration) -> Result<bool> {
        let response = timeout(duration, self.send_with_response(Request::Ping))
            .await
            .map_err(|_| super::IpcError::PingTimeout)??;

        Ok(response == Response::Pong)
    }
}

#[cfg(test)]
mod tests {
    use super::{Request, Response, read, send};
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::UnixStream,
    };

    #[tokio::test]
    async fn read_request_test() {
        let (mut writer, stream) = UnixStream::pair().expect("Failed to create socket pair");
        writer
            .write_all(b"\"Ping\"\n")
            .await
            .expect("Failed to write request");

        let mut reader = BufReader::new(stream);
        let request = read::<Request>(&mut reader)
            .await
            .expect("Failed to read request");

        assert_eq!(request, Request::Ping);
    }

    #[tokio::test]
    async fn send_response_test() {
        let (mut stream, peer) = UnixStream::pair().expect("Failed to create socket pair");

        send(&mut stream, Response::Pong)
            .await
            .expect("Failed to send response");

        let mut reader = BufReader::new(peer);
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .await
            .expect("Failed to read response");

        assert_eq!(line, "\"Pong\"\n");
    }

    #[tokio::test]
    async fn buffered_messages_test() {
        let (mut stream, peer) = UnixStream::pair().expect("Failed to create socket pair");

        for _ in 0..3 {
            send(&mut stream, Request::Ping)
                .await
                .expect("Failed to send request");
        }

        let mut reader = BufReader::new(peer);

        for _ in 0..3 {
            let request = read(&mut reader).await.expect("Failed to read request");

            assert_eq!(Request::Ping, request);
        }
    }
}
