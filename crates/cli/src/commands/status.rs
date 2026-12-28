/*
 *  spyland-cli — command line interface for spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

use crate::config::Theme;
use anyhow::Result;
use iocraft::prelude::*;
use spyland_lib::{
    db::{
        Database, OpenDefaultError,
        schema::{self, SchemaVersion},
    },
    ipc::{AsyncIpcClient, IpcError},
    path,
};
use time::{Duration, OffsetDateTime, UtcOffset};

trait Statusable {
    fn status(&self, theme: &Theme) -> (&str, Option<String>, Color);
}

#[derive(Props)]
struct StatusProps<'a, S: Statusable + Send + Sync> {
    #[iocraft(required)]
    brief: &'a bool,
    #[iocraft(required)]
    theme: &'a Theme,
    #[iocraft(required)]
    status: S,
}

#[component]
fn Status<'a, S: Statusable + Send + Sync + 'static>(
    props: &'a StatusProps<'a, S>,
) -> impl Into<AnyElement<'a>> {
    let (message, additional_message, color) = props.status.status(props.theme);

    element! {
        View(flex_direction: FlexDirection::Column) {
            Text(content: message, color)
            #(
                if !props.brief {
                    additional_message.map(|s| element!(
                        Text(content: format!("({s})"), color: props.theme.status_additional_message)
                    ))
                } else {
                    None
                }
            )
        }
    }
}

pub enum SocketStatus {
    DaemonIsRunning,
    PingFailed(IpcError),
    ProtocolError,
    SocketUnavailable(IpcError),
}

impl Statusable for SocketStatus {
    fn status(&self, theme: &Theme) -> (&str, Option<String>, Color) {
        use SocketStatus::{DaemonIsRunning, PingFailed, ProtocolError, SocketUnavailable};

        match self {
            DaemonIsRunning => ("Daemon is running", None, theme.status_good),
            PingFailed(e) => ("Ping failed", Some(format!("{e}")), theme.status_error),
            ProtocolError => (
                "Unexpected response",
                Some("maybe it is not a spyland daemon?".to_string()),
                theme.status_error,
            ),
            SocketUnavailable(e) => (
                "Unavailable",
                Some(format!("{e}")),
                theme.status_unreachable,
            ),
        }
    }
}

pub enum DatabaseVersion {
    Current,
    UnknownVersion,
    MigrateNeeded(SchemaVersion),
    LookupFailed(OpenDefaultError),
}

impl Statusable for DatabaseVersion {
    fn status(&self, theme: &Theme) -> (&str, Option<String>, Color) {
        use DatabaseVersion::{Current, LookupFailed, MigrateNeeded, UnknownVersion};

        match self {
            Current => ("Current", None, theme.status_good),
            UnknownVersion => ("Unknown", None, theme.status_warning),
            MigrateNeeded(v) => (
                "Legacy",
                Some(format!("consider migrate from v{}", v.clone() as i8)),
                theme.status_warning,
            ),
            LookupFailed(e) => (
                "Lookup failed",
                Some(format!("{e}")),
                theme.status_unreachable,
            ),
        }
    }
}

pub enum DatabaseStatus {
    Good,
    Old,
    Empty,
    QueryFailed(anyhow::Error),
}

impl Statusable for Option<DatabaseStatus> {
    fn status(&self, theme: &Theme) -> (&str, Option<String>, Color) {
        use DatabaseStatus::{Empty, Good, Old, QueryFailed};

        if let Some(s) = self {
            match s {
                Good => ("Good", None, theme.status_good),
                Old => ("Old", None, theme.status_warning),
                Empty => ("Empty", None, theme.status_warning),
                QueryFailed(e) => ("Querying failed", Some(format!("{e}")), theme.status_error),
            }
        } else {
            ("Lookup failed", None, theme.status_unreachable)
        }
    }
}

pub async fn fetch_status() -> Result<(SocketStatus, DatabaseVersion, Option<DatabaseStatus>)> {
    let socket_status = match AsyncIpcClient::open_default().await {
        Ok(mut client) => match client.ping().await {
            Ok(true) => SocketStatus::DaemonIsRunning, // success ping
            Ok(false) => SocketStatus::ProtocolError,  // unexpected response
            Err(e) => SocketStatus::PingFailed(e),     // sending request failed
        },
        Err(e) => SocketStatus::SocketUnavailable(e), // socket is unreachable
    };

    let db_status;
    let db_version;

    match Database::open_default().await {
        Ok(db) => {
            db_version = match db.version().to_owned() {
                // db unrecognized this version (unknown `PRAGMA user_version`)
                SchemaVersion::Unknown => DatabaseVersion::UnknownVersion,
                // version is below current
                ver if ver < schema::VERSION => DatabaseVersion::MigrateNeeded(ver),
                // version is current
                schema::VERSION => DatabaseVersion::Current,
                // version is greater than current
                _ => DatabaseVersion::UnknownVersion,
            };
            db_status = Some(match db.query_last(1).await {
                Ok(q) => match q.last() {
                    Some(last) => {
                        let offset = UtcOffset::current_local_offset()?;
                        let current_datetime = OffsetDateTime::now_utc().to_offset(offset);
                        let last_datetime =
                            OffsetDateTime::from_unix_timestamp(last.end)?.to_offset(offset);

                        if (current_datetime - last_datetime) > Duration::days(30) {
                            DatabaseStatus::Old // db's last session was 30 days ago
                        } else {
                            DatabaseStatus::Good // all is good
                        }
                    }
                    None => DatabaseStatus::Empty, // database is empty
                },
                // error has occured
                Err(e) => DatabaseStatus::QueryFailed(anyhow::Error::new(e)),
            });
        }
        Err(e) => {
            db_status = None;
            db_version = DatabaseVersion::LookupFailed(e);
        }
    };

    Ok((socket_status, db_version, db_status))
}

pub fn status(
    (socket_status, db_version, db_status): (SocketStatus, DatabaseVersion, Option<DatabaseStatus>),
    theme: Theme,
) {
    element! {
        View(flex_direction: FlexDirection::Column, gap: 1) {
            View(flex_direction: FlexDirection::Column) {
                Text(
                    content: "Daemon",
                    weight: Weight::Bold,
                    align: TextAlign::Center
                )

                View {
                    Text(content: "Socket: ", weight: Weight::Bold)
                    Text(content: format!("{:#?}", path::get_socket_path().unwrap_or_default()))
                }
                View {
                    Text(content: "Status: ", weight: Weight::Bold)
                    Status<SocketStatus>(status: socket_status, brief: &false, theme: &theme)
                }
            }

            View(flex_direction: FlexDirection::Column) {
                Text(
                    content: "Database",
                    weight: Weight::Bold,
                    align: TextAlign::Center
                )

                View {
                    Text(content: "Path: ", weight: Weight::Bold)
                    Text(content: format!("{:#?}", path::get_database_path().unwrap_or_default()))
                }
                View {
                    Text(content: "Version: ", weight: Weight::Bold)
                    Status<DatabaseVersion>(status: db_version, brief: &false, theme: &theme)
                }
                View {
                    Text(content: "Status: ", weight: Weight::Bold)
                    Status<Option<DatabaseStatus>>(status: db_status, brief: &false, theme: &theme)
                }
            }
        }
    }
    .print();
}

pub fn status_brief(
    (socket_status, db_version, db_status): (SocketStatus, DatabaseVersion, Option<DatabaseStatus>),
    theme: Theme,
) {
    element! {
        View(flex_direction: FlexDirection::Column) {
            View {
                Text(content: "Socket status: ", weight: Weight::Bold)
                Status<SocketStatus>(status: socket_status, brief: &true, theme: &theme)
            }

            View(padding_top: 1) {
                Text(content: "Database version: ", weight: Weight::Bold)
                Status<DatabaseVersion>(status: db_version, brief: &true, theme: &theme)
            }
            View {
                Text(content: "Database status: ", weight: Weight::Bold)
                Status<Option<DatabaseStatus>>(status: db_status, brief: &true, theme: &theme)
            }
        }
    }
    .print();
}
