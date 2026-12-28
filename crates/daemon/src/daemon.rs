/*
 *  spylandd — background daemon for continuous screen time tracking
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use spyland_core::{
    Event,
    manager::{Clock, Response, SessionManager},
};
use spyland_lib::{
    config::ConfigFile,
    db::Database,
    ipc::{
        AsyncIpcConnection, AsyncIpcServer,
        protocol::{self, Request as IpcRequest, Response as IpcResponse},
    },
};

use anyhow::{Context, Result};
use log::{debug, error, info, trace, warn};
use tokio::{sync::watch, task::JoinSet};

pub trait Ticker {
    async fn wait_for_tick(&mut self) -> Option<()>;
}

pub struct Daemon<C: Clock, T: Ticker> {
    session_manager: Arc<Mutex<SessionManager<C>>>,
    ticker: T,
    db: Database,
    server: AsyncIpcServer,
}

impl<C: Clock, T: Ticker> Daemon<C, T> {
    pub async fn new(
        mut db: Database,
        server: AsyncIpcServer,
        ticker: T,
        config_path: PathBuf,
        clock: C,
    ) -> Result<Self> {
        let mut sm = SessionManager::new(clock);
        let config_file = ConfigFile::new(config_path)?;

        sm.set_config(config_file.get_section_by_name("core")?);

        db.create().await.context("Failed to create database")?;

        Ok(Self {
            session_manager: Arc::new(Mutex::new(sm)),
            ticker,
            server,
            db,
        })
    }
}

impl<C: Clock + Send + 'static, T: Ticker + Send + 'static> Daemon<C, T> {
    pub async fn run(self) -> Result<()> {
        let Self {
            session_manager,
            ticker: ti,
            db,
            server: sv,
        } = self;

        let mut tasks = JoinSet::new();
        let (shtd_tx, shtd_rx) = watch::channel(false);

        let sm = session_manager.clone();
        let sh = shtd_rx.clone();
        tasks.spawn_local(async move { ("tick", Self::tick_handler(sm, ti, db, sh).await) });

        let sm = session_manager.clone();
        let sh = shtd_rx;
        tasks.spawn_local(async move { ("ipc", Self::ipc_server(sv, sm, sh).await) });

        let mut first_error = None;

        // Iterate each task to log an error
        while let Some(result) = tasks.join_next().await {
            if first_error.is_none() {
                // Triggering shutdown for other workers
                let _ = shtd_tx.send(true);

                // Capturing the first error
                first_error = Some(match result {
                    Ok((name, task_result)) => match task_result {
                        Ok(()) => {
                            error!("The worker task '{name}' exited unexpectedly");
                            anyhow::anyhow!("Task '{name}' unexpectedly exited")
                        }
                        Err(e) => {
                            error!("The worker task '{name}' failed due to error: {e:#}");
                            e.context(format!("Task '{name}' failed"))
                        }
                    },
                    Err(e) => {
                        error!("A task panicked or was cancelled: {e:#}");
                        anyhow::Error::new(e).context("Task panicked or was cancelled")
                    }
                });
            } else {
                match result {
                    Ok((name, Ok(()))) => debug!("The worker task '{name}' stopped"),
                    Ok((name, Err(e))) => {
                        debug!("The worker task '{name}' failed during shutdown: {e:#}")
                    }
                    Err(e) => debug!("join_next() failed during shutdown: {e:#}"),
                };
            }
        }

        first_error.map_or(Ok(()), Err)
    }

    async fn tick_handler(
        session_manager: Arc<Mutex<SessionManager<C>>>,
        mut ticker: T,
        database: Database,
        mut shutdown: watch::Receiver<bool>,
    ) -> Result<()> {
        trace!("tick_handler()");

        loop {
            tokio::select! {
                tick = ticker.wait_for_tick() => match tick {
                    Some(()) => {
                        let (response, session) = {
                            let mut sm = session_manager.lock().unwrap();

                            let response = sm.handle_event(Event::Tick);
                            let session = matches!(response, Response::Flushed { .. })
                                .then(|| sm.sessions().last().cloned())
                                .flatten();

                            (response, session)
                        };

                        if let (Response::Flushed { merged }, Some(session)) = (response, session) {
                            if !merged {
                                database.insert(session.into()).await
                            } else {
                                database.update_last(session.into()).await
                            }
                            .context("Database operation failed")?;
                        }
                    },
                    None => return Ok(()),
                },

                _ = shutdown.wait_for(|&stop| stop) => {
                    return Ok(());
                },
            };
        }
    }

    async fn ipc_server(
        server: AsyncIpcServer,
        session_manager: Arc<Mutex<SessionManager<C>>>,
        mut shutdown: watch::Receiver<bool>,
    ) -> Result<()> {
        use spyland_lib::ipc::IpcError;
        use std::io::ErrorKind;

        trace!("ipc_server()");

        info!("Waiting for backend...");

        let mut cons = JoinSet::new();

        loop {
            tokio::select! {
                connection = server.accept() => {
                    match connection {
                        Ok(conn) => {
                            let sm = session_manager.clone();
                            cons.spawn_local(async move {
                                Self::connection_handler(conn, sm).await
                            });
                        },
                        Err(IpcError::IoOperationFailed { source }) => match source.kind() {
                            ErrorKind::ConnectionAborted | ErrorKind::Interrupted => {
                                debug!("An accepting connection was interrupted");
                            },
                            ErrorKind::InvalidInput | ErrorKind::PermissionDenied => {
                                return Err(source).context("Current socket is invalid")
                            },
                            _ => warn!("Failed to accept connection: {source}"),
                        },
                        Err(_) => unreachable!("AsyncIpcServer::accept() should only return IoOperationFailed"),
                    }
                }

                Some(joined) = cons.join_next(), if !cons.is_empty() => {
                    match joined {
                        // Task exited naturally
                        Ok(Ok(())) => {},
                        // Task failed with an error
                        Ok(Err(e)) => warn!("IPC connection failed: {e:#}"),
                        // Task panicked (most likely poisoned sm lock)
                        Err(e) => return Err(e).context("IPC connection task panicked"),
                    }
                }

                _ = shutdown.wait_for(|&stop| stop) => {
                    cons.abort_all();
                    return Ok(());
                }
            };
        }
    }

    async fn connection_handler(
        mut conn: AsyncIpcConnection,
        session_manager: Arc<Mutex<SessionManager<C>>>,
    ) -> Result<()> {
        use spyland_lib::ipc::protocol::ServerError;

        let mut registered: Option<bool> = None;

        use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};

        let pid = match getsockopt(conn.stream(), PeerCredentials) {
            Ok(cred) => cred.pid().to_string(),
            Err(e) => e.desc().to_owned(),
        };

        loop {
            match conn.read().await {
                Ok(request) => {
                    let response = match request {
                        IpcRequest::Ping => IpcResponse::Pong,
                        IpcRequest::Handshake {
                            protocol_version,
                            backend_name,
                        } => match registered {
                            None => match protocol_version <= protocol::VERSION {
                                true => {
                                    info!(
                                        "The '{backend_name}' ({pid}) backend is accepted! Protocol version: {protocol_version}"
                                    );

                                    registered = Some(true);

                                    IpcResponse::HandshakeSuccessful
                                }
                                false => {
                                    warn!(
                                        "The '{backend_name}' ({pid}) backend was rejected due to version incompatibility.",
                                    );
                                    debug!("{protocol_version} > {}", protocol::VERSION);

                                    registered = Some(false);

                                    IpcResponse::Error(ServerError::ClientIncompability)
                                }
                            },
                            Some(_) => {
                                warn!("Attempt to reperform handshake by '{backend_name}' ({pid})");
                                IpcResponse::Error(ServerError::ReperformHandshake)
                            }
                        },
                        IpcRequest::Event(event) => {
                            if registered.is_some_and(|r| r /* == true */) {
                                IpcResponse::EventResponse(
                                    session_manager.lock().unwrap().handle_event(event),
                                )
                            } else {
                                IpcResponse::Error(ServerError::UnregisteredClient)
                            }
                        }
                    };

                    conn.send(response)
                        .await
                        .context("Failed to send response")?;
                }
                Err(err) => {
                    use spyland_lib::ipc::IpcError;

                    match err {
                        IpcError::IoOperationFailed { source } => warn!(
                            "I/O reading from {pid} failed: {source:#}. The connection will be closed."
                        ),

                        IpcError::SerdeJsonError { source } => {
                            // yes, i know that there is .classify() method, but for pattern
                            // matching it requires serde_json types, which requires add unnecessary
                            // dependency
                            if source.is_eof() {
                                debug!("Received EOF by {pid}. Assuming the connection is closed.");
                            } else if source.is_syntax() {
                                warn!(
                                    "Received unvaild JSON by {pid}. The connection will be closed."
                                );
                            } else if source.is_data() {
                                warn!(
                                    "Serialization of received by {pid} JSON failed. The connection will be closed."
                                );
                            } else {
                                unreachable!("serde_json should not return I/O errors");
                            }
                        }

                        _ => unreachable!("Any other error should not be returned here"),
                    };

                    if registered.is_some_and(|r| r /* == true */) {
                        session_manager
                            .lock()
                            .unwrap()
                            .handle_event(Event::Idle(true));
                    }
                    return Ok(());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Daemon, Ticker};
    use anyhow::Result;
    use spyland_core::manager::Clock;
    use spyland_lib::{
        db::Database,
        ipc::{
            AsyncIpcServer, IpcClient,
            protocol::{Request, Response, ServerError, VERSION},
        },
    };
    use std::{future, path::PathBuf, time::Duration};
    use tempfile::TempDir;
    use tokio::{task::JoinHandle, task::LocalSet, time::timeout};

    struct TestClock;

    impl Clock for TestClock {
        fn now(&self) -> i64 {
            1
        }
    }

    struct TestTicker;

    impl Ticker for TestTicker {
        async fn wait_for_tick(&mut self) -> Option<()> {
            future::pending().await
        }
    }

    struct TestDriver {
        daemon: Option<Daemon<TestClock, TestTicker>>,
        task: Option<JoinHandle<Result<()>>>,
        socket_path: PathBuf,
        _temp_dir: TempDir,
    }

    impl TestDriver {
        async fn new() -> Result<Self> {
            let temp_dir = tempfile::tempdir()?;
            let database_path = temp_dir.path().join("spyland.sqlite");
            let config_path = temp_dir.path().join("config.toml");
            let socket_path = temp_dir.path().join("spyland.sock");
            std::fs::write(&config_path, "")?;

            let daemon = Daemon::new(
                Database::open(database_path, true).await?,
                AsyncIpcServer::new(socket_path.clone())?,
                TestTicker,
                config_path,
                TestClock,
            )
            .await?;

            Ok(Self {
                daemon: Some(daemon),
                task: None,
                socket_path,
                _temp_dir: temp_dir,
            })
        }

        fn start(&mut self) {
            let daemon = self.daemon.take().expect("Test daemon already started");
            self.task = Some(tokio::task::spawn_local(daemon.run()));
        }

        async fn stop(&mut self) {
            if let Some(task) = self.task.take() {
                task.abort();
                let _ = task.await;
            }
        }
    }

    #[tokio::test]
    async fn simple_ping_test() {
        LocalSet::new()
            .run_until(async {
                let mut d = TestDriver::new()
                    .await
                    .expect("Failed to initialize daemon");

                d.start();

                let socket_path = d.socket_path.clone();

                let client_task = tokio::task::spawn_blocking(move || {
                    let mut client =
                        IpcClient::new(socket_path).expect("Failed to connect to daemon");
                    client.ping().expect("Failed to ping daemon")
                });

                let ping = timeout(Duration::from_secs(1), client_task)
                    .await
                    .expect("Daemon did not respond")
                    .expect("IPC client task failed");

                assert!(ping, "Unexpected response");

                d.stop().await;
            })
            .await;
    }

    #[tokio::test]
    async fn ipc_conversation_test() {
        LocalSet::new()
            .run_until(async {
                let mut d = TestDriver::new()
                    .await
                    .expect("Failed to initialize daemon");

                d.start();

                let socket_path = d.socket_path.clone();

                let client_task = tokio::task::spawn_blocking(move || {
                    let mut client =
                        IpcClient::new(socket_path).expect("Failed to connect to daemon");

                    // 1. Normal handshake
                    client
                        .send(Request::Handshake {
                            protocol_version: VERSION,
                            backend_name: "test".to_string(),
                        })
                        .expect("Client sending failed");

                    assert_eq!(
                        client.read().expect("Failed to read response"),
                        Response::HandshakeSuccessful,
                        "Expected a handshake success"
                    );

                    // 2. Sending event
                    client
                        .send(Request::Event(spyland_core::Event::Tick))
                        .expect("Client sending failed");

                    assert!(
                        matches!(
                            client.read().expect("Failed to read response"),
                            Response::EventResponse(_),
                        ),
                        "Unexpected failure"
                    );
                });

                timeout(Duration::from_secs(1), client_task)
                    .await
                    .expect("Daemon did not respond")
                    .expect("Client assertments failed");

                d.stop().await;
            })
            .await;
    }

    #[tokio::test]
    async fn ipc_bad_conversation_handling_test() {
        LocalSet::new()
            .run_until(async {
                let mut d = TestDriver::new()
                    .await
                    .expect("Failed to initialize daemon");

                d.start();

                let socket_path = d.socket_path.clone();

                let client_task = tokio::task::spawn_blocking(move || {
                    let mut client =
                        IpcClient::new(socket_path).expect("Failed to connect to daemon");

                    // 1. Sending event without registration
                    client
                        .send(Request::Event(spyland_core::Event::Tick))
                        .expect("Client sending failed");

                    assert_eq!(
                        client.read().expect("Failed to read response"),
                        Response::Error(ServerError::UnregisteredClient),
                        "Expected an unregistered error"
                    );

                    // 2. Handshake with incompable version
                    client
                        .send(Request::Handshake {
                            protocol_version: VERSION + 2,
                            backend_name: "too new backend".to_string(),
                        })
                        .expect("Client sending failed");

                    assert_eq!(
                        client.read().expect("Failed to read response"),
                        Response::Error(ServerError::ClientIncompability),
                        "Expected an incompability error"
                    );

                    // 3. Reperform handshake twice
                    client
                        .send(Request::Handshake {
                            // values here not matters
                            protocol_version: 0,
                            backend_name: String::new(),
                        })
                        .expect("Client sending failed");

                    assert_eq!(
                        client.read().expect("Failed to read response"),
                        Response::Error(ServerError::ReperformHandshake),
                        "Expected a ReperformHandshake error"
                    );
                });

                timeout(Duration::from_secs(1), client_task)
                    .await
                    .expect("Daemon did not respond")
                    .expect("Client assertments failed");

                d.stop().await;
            })
            .await;
    }
}
