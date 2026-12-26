/*
 *  spylandd — background daemon for continuous screen time tracking
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

use anyhow::Result;
use log::info;
use spyland_core::manager::Clock;
use std::path::PathBuf;

use crate::daemon::{Daemon, Ticker};
use clap::Parser;
use spyland_lib::{
    db::Database,
    ipc::AsyncIpcServer,
    path::{ensure_config_path, ensure_database_path, ensure_socket_path},
};

mod daemon;

#[derive(Parser)]
#[command(
    version,
    about = "Screen time daemon for Wayland",
    long_about = "Background daemon for continuous screen time tracking
Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
Licensed under the GNU General Public License v3.0
See source code on GitHub: https://github.com/spyland-dev/spyland"
)]
struct Cli {
    /// Path to database file
    #[arg(short = 'D', long)]
    database: Option<PathBuf>,
    /// Path to socket
    #[arg(short = 'S', long)]
    socket: Option<PathBuf>,
    /// Path to config file
    #[arg(short = 'C', long)]
    config: Option<PathBuf>,

    /// Sets log level
    #[arg(short, long, env = "RUST_LOG")]
    log_level: Option<log::LevelFilter>,
}

#[tokio::main(flavor = "local")]
async fn main() -> Result<()> {
    let args = Cli::parse();

    let mut builder = env_logger::Builder::from_default_env();

    if let Some(log) = args.log_level {
        builder.filter_level(log);
    }

    builder.init();

    info!("Starting spyland daemon...");

    let database = args.database.unwrap_or(ensure_database_path()?);
    let socket = args.socket.unwrap_or(ensure_socket_path()?);
    let config = args.config.unwrap_or(ensure_config_path()?);

    // SAFETY: 1 != 0
    let seconds = unsafe { NonZeroU64::new(1).unwrap_unchecked() };

    let daemon = Daemon::new(
        Database::open(database, true).await?,
        AsyncIpcServer::new(socket)?,
        SystemTicker::aligned_seconds(seconds)?,
        config,
        SystemClock {},
    )
    .await?;

    daemon.run().await
}

use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time went backwards")
            .as_secs()
            .try_into()
            .unwrap()
    }
}

use std::num::NonZeroU64;
use tokio::time::{Instant, Interval, MissedTickBehavior, interval_at};

struct SystemTicker {
    interval: Interval,
}

impl SystemTicker {
    pub fn aligned_seconds(period: NonZeroU64) -> Result<Self, std::time::SystemTimeError> {
        let period = period.get();

        let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
        let remainder = now.as_secs() % period;
        let nanos = now.subsec_nanos();

        let delay = if nanos == 0 {
            Duration::from_secs(period - remainder)
        } else {
            Duration::new(period - remainder - 1, 1_000_000_000 - nanos)
        };

        let period = Duration::from_secs(period);
        let mut interval = interval_at(Instant::now() + delay, period);
        interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        Ok(Self { interval })
    }
}

impl Ticker for SystemTicker {
    async fn wait_for_tick(&mut self) -> Option<()> {
        self.interval.tick().await;

        Some(())
    }
}
