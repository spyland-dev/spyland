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
    db::Db,
    ipc::{
        AsyncIpcConnection, AsyncIpcServer,
        protocol::{self, Request as IpcRequest, Response as IpcResponse},
    },
};

use anyhow::{Context, Result};
use log::{debug, info, trace, warn};

pub trait Ticker {
    async fn wait_for_tick(&mut self) -> Option<()>;
}

pub struct Daemon<C: Clock, T: Ticker> {
    session_manager: Arc<Mutex<SessionManager<C>>>,
    ticker: T,
    db: Db,
    server: AsyncIpcServer,
}

impl<C: Clock, T: Ticker> Daemon<C, T> {
    pub async fn new(
        db: Db,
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

        let sm = session_manager.clone();
        let tick_task = tokio::task::spawn_local(async move {
            Self::tick_handler(sm, ti, db).await;
        });

        let sm = session_manager.clone();
        let ipc_task = tokio::task::spawn_local(async move { Self::ipc_server(sv, sm).await });
        tokio::try_join!(tick_task, ipc_task)?;

        Ok(())
    }

    async fn tick_handler(
        session_manager: Arc<Mutex<SessionManager<C>>>,
        mut ticker: T,
        database: Db,
    ) {
        trace!("tick_handler()");

        while ticker.wait_for_tick().await.is_some() {
            let (response, session) = {
                let mut sm_lock = session_manager.lock().unwrap();
                let response = sm_lock.handle_event(Event::Tick);
                let session = if let Response::Flushed { .. } = response {
                    sm_lock.sessions().last().cloned()
                } else {
                    None
                };
                (response, session)
            };

            if let Response::Flushed { merged } = response
                && let Some(session) = session
            {
                if !merged {
                    database.insert(session.into()).await
                } else {
                    database.update_last(session.into()).await
                }
                .expect("Database operation failed");
            }
        }
    }

    async fn ipc_server(server: AsyncIpcServer, session_manager: Arc<Mutex<SessionManager<C>>>) {
        trace!("ipc_server()");

        info!("Waiting for backend...");

        loop {
            let conn = server.accept().await.expect("Accept new connection failed");

            let sm = session_manager.clone();
            tokio::task::spawn_local(async move {
                Self::connection_handler(conn, sm).await;
            });
        }
    }

    async fn connection_handler(
        mut conn: AsyncIpcConnection,
        session_manager: Arc<Mutex<SessionManager<C>>>,
    ) {
        use spyland_lib::ipc::protocol::ServerError;

        let mut registered: Option<bool> = None;

        loop {
            match conn.read().await {
                Ok(request) => {
                    let response = match request {
                        IpcRequest::Ping => IpcResponse::Pong,
                        IpcRequest::Handshake {
                            protocol_version,
                            backend_name,
                        } => {
                            use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};

                            let pid = match getsockopt(conn.stream(), PeerCredentials) {
                                Ok(cred) => cred.pid().to_string(),
                                Err(e) => e.desc().to_owned(),
                            };

                            match registered {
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
                                    warn!(
                                        "Attempt to reperform handshake by '{backend_name}' ({pid})"
                                    );
                                    IpcResponse::Error(ServerError::RePerformHandshake)
                                }
                            }
                        }
                        IpcRequest::Event(event) => {
                            // Ignore registration for debug builds to possible conditions when
                            // accessing the daemon IPC directly for debugging.
                            if cfg!(debug_assertions)
                                || registered.is_some_and(|r| r /* == true */)
                            {
                                IpcResponse::EventResponse(
                                    session_manager.lock().unwrap().handle_event(event),
                                )
                            } else {
                                IpcResponse::Error(ServerError::UnregisteredClient)
                            }
                        }
                    };

                    conn.send(response).await.expect("Failed to send response");
                }
                Err(err) => {
                    warn!("Read failed: '{err:#}'. Connection will be shutdown.");
                    if registered.is_some_and(|r| r /* == true */) {
                        session_manager
                            .lock()
                            .unwrap()
                            .handle_event(Event::Idle(true));
                    }
                    break;
                }
            }
        }
    }
}
