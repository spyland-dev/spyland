/*
 *  spyland-cli — command line interface for spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use spyland_lib::{
    db::schema::{self, SchemaVersion},
    ipc::IpcClient,
    path,
};
use sqlx::{SqlitePool, sqlite::SqliteConnectOptions};
use time::{OffsetDateTime, format_description};

pub async fn migrate(do_backup: bool, backup_path: Option<PathBuf>) -> Result<()> {
    println!("Initializating migration");

    println!("Check daemon");
    let ping = IpcClient::open_default().and_then(|mut c| c.ping());

    if let Ok(true) = ping {
        bail!("Daemon running right now");
    }

    let path = path::get_database_path()?;

    let pool = SqlitePool::connect_with(SqliteConnectOptions::new().filename(&path))
        .await
        .context("Connecting to database failed")?;

    let version = schema::inspect(&pool).await?;

    match version {
        SchemaVersion::Unknown => bail!("Unknown version"),
        schema::VERSION => bail!("Version is already current"),

        SchemaVersion::PreReleaseV0 => {
            if do_backup {
                let date = OffsetDateTime::now_local()?.date();
                let format = format_description::parse("[year]-[month]-[day]")?;
                let date_string = date.format(&format)?;

                let backup_path = match backup_path {
                    Some(p) => p,
                    None => {
                        let mut backup_path = path.clone();
                        backup_path.set_file_name(format!("backup.{date_string}.sqlite"));

                        backup_path
                    }
                };

                println!("Copying {path:?} to {backup_path:?}");
                std::fs::copy(path, backup_path).context("Copying failed")?;

                println!("Backup done");
            } else {
                println!("Backup skipped");
            }

            println!("Migrate started");
            schema::v0::migrate(&pool)
                .await
                .context("Migration failed; Changes were not commited")?
        }
    };

    println!("Done");

    Ok(())
}
