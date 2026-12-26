/*
 *  spyland-core — session tracking engine
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

mod common;

use common::TestDriver;
use spyland_core::manager::Configuration;
use spyland_core::{Event, State};

#[test]
fn flush_interval_test() {
    let mut d = TestDriver::new();
    const FLUSH_INTERVAL: i64 = 5;

    d.mgr.set_config(Configuration {
        flush_interval: FLUSH_INTERVAL,
        min_session_duration: 0,
        ..Default::default()
    });

    d.event(Event::ActiveWindowChanged(Some("alacritty".into())));
    d.tick(FLUSH_INTERVAL);

    assert_eq!(d.mgr.sessions().len(), 1, "The session must be flushed");
}

#[test]
fn ignored_applications_test() {
    let mut d = TestDriver::new();

    const APP_ID: &str = "Terraria.bin.x86_64";

    // 1.1. Specify the configuration.
    d.mgr.set_config(Configuration {
        ignored_applications: vec![APP_ID.into()],
        ..Default::default()
    });

    // 1.2. Sending ignored app.
    d.event(Event::ActiveWindowChanged(Some(APP_ID.into())));
    d.tick(999999);

    d.flush();

    // 1.3. Should be idle as it is default behavior.
    let session = &d.mgr.sessions()[0];
    assert_eq!(session.state, State::Idle);

    // 2.1. Now remove the idle behavior.
    d.mgr.set_config(Configuration {
        ignored_applications: vec![APP_ID.into()],
        ignore_application_idle_behavior: false,
        ..Default::default()
    });

    // 2.2. Sending the same app.
    d.event(Event::ActiveWindowChanged(Some(APP_ID.into())));
    d.tick(999999);

    d.flush();

    // 2.3. Even idle session should not be created.
    assert_eq!(d.mgr.sessions().len(), 1);
}

#[test]
fn ignored_application_bug_test() {
    let mut d = TestDriver::new();

    const APP_ID1: &str = "zen";
    const APP_TIME1: i64 = 20;
    const APP_ID2: &str = "Terraria.bin.x86_64";

    d.mgr.set_config(Configuration {
        ignored_applications: vec![APP_ID2.into()],
        ..Default::default()
    });

    d.event(Event::ActiveWindowChanged(Some(APP_ID1.into())));
    d.tick(APP_TIME1);

    // Previously, the session created above was just keeping
    // the duration expanding when the ignored applications were focused.

    d.flush();

    d.event(Event::ActiveWindowChanged(Some(APP_ID2.into())));
    d.tick(999999);

    d.flush();

    let first = &d.mgr.sessions()[0];
    assert_eq!(first.end, APP_TIME1);

    let second = &d.mgr.sessions()[1];
    assert_eq!(second.state, State::Idle);
}

#[test]
fn min_session_duration_test() {
    let mut d = TestDriver::new();

    d.mgr.set_config(Configuration {
        min_session_duration: 10,
        ..Default::default()
    });

    d.event(Event::ActiveWindowChanged(Some("firefox".into())));
    d.advance(20);
    d.flush();
    assert_eq!(d.mgr.sessions().len(), 1);

    d.event(Event::ActiveWindowChanged(Some("zen".into())));
    d.advance(5);
    d.flush();
    assert_eq!(d.mgr.sessions().len(), 1);
}
