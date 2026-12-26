/*
 *  spyland-core — session tracking engine
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

use spyland_core::analytics::{SessionAnalytics, SessionSelector, group_sessions};
use spyland_core::{Event, Session, State};

mod common;
use common::TestDriver;

#[test]
fn analytic_test() {
    let mut d = TestDriver::new();

    d.event(Event::ActiveWindowChanged(Some(
        "org.telegram.desktop".into(),
    )));
    d.advance(12);
    d.flush();

    d.event(Event::ActiveWindowChanged(Some("firefox".into())));
    d.advance(12);
    d.flush();

    d.event(Event::ActiveWindowChanged(None));
    d.advance(12);
    d.flush();

    d.event(Event::ActiveWindowChanged(Some(
        "org.telegram.desktop".into(),
    )));
    d.advance(12);
    d.flush();

    let analytics = SessionAnalytics::new(d.mgr.sessions().clone());
    assert_eq!(analytics.total_screen_time(), 36);
}

#[test]
fn analytic_app_time_test() {
    let mut d = TestDriver::new();

    const APP_ID: &str = "org.gnome.Loupe";

    d.event(Event::ActiveWindowChanged(Some(APP_ID.into())));
    d.advance(16);
    d.flush();

    d.event(Event::ActiveWindowChanged(Some("firefox".into())));
    d.advance(14);
    d.flush();

    d.event(Event::ActiveWindowChanged(Some(
        "org.telegram.desktop".into(),
    )));
    d.advance(20);
    d.flush();

    d.event(Event::ActiveWindowChanged(Some(APP_ID.into())));
    d.advance(4);
    d.flush();

    d.event(Event::ActiveWindowChanged(Some("alacritty".into())));
    d.advance(6);
    d.flush();

    let analytics = SessionAnalytics::new(d.mgr.sessions().clone());
    assert_eq!(analytics.screen_time_app(APP_ID.into()), 20);
}

#[test]
fn analytic_idle_test() {
    let mut d = TestDriver::new();

    d.event(Event::ActiveWindowChanged(Some("kitty".into())));
    d.advance(40);

    d.event(Event::ActiveWindowChanged(Some("firefox".into())));
    d.advance(16);

    d.event(Event::ActiveWindowChanged(None));
    d.advance(24);

    d.event(Event::ActiveWindowChanged(Some("kitty".into())));
    d.advance(38);

    d.event(Event::ActiveWindowChanged(Some("kitty".into())));
    d.advance(2);

    let analytics = SessionAnalytics::new(d.mgr.sessions().clone());
    assert_eq!(analytics.idle_time(), 24);
}

#[test]
fn analytic_time_for_each_app_test() {
    let mut d = TestDriver::new();

    const APP_ID1: &str = "kitty";
    const APP_ID2: &str = "firefox";
    const APP_ID3: &str = "org.telegram.desktop";

    d.event(Event::ActiveWindowChanged(Some(APP_ID1.into())));
    d.advance(28);

    d.event(Event::ActiveWindowChanged(Some(APP_ID3.into())));
    d.advance(16);

    d.event(Event::ActiveWindowChanged(Some(APP_ID1.into())));
    d.advance(22);

    d.event(Event::ActiveWindowChanged(Some(APP_ID2.into())));
    d.advance(32);

    let analytics = SessionAnalytics::new(d.mgr.sessions().clone());
    let hash_map = analytics.time_for_each_app();

    assert_eq!(hash_map.len(), 3);

    let time = hash_map[&State::Active {
        app_id: APP_ID1.into(),
        workspace: None,
    }];
    assert_eq!(time, 28 + 22);

    let time = hash_map[&State::Active {
        app_id: APP_ID2.into(),
        workspace: None,
    }];
    assert_eq!(time, 32);

    let time = hash_map[&State::Active {
        app_id: APP_ID3.into(),
        workspace: None,
    }];
    assert_eq!(time, 16);
}

#[test]
fn group_sessions_test() {
    // 1. Creating some sessions
    const S1_APP_ID: &str = "firefox";
    const S1_START: i64 = 0;

    let s1 = Session {
        start: S1_START,
        end: 10,
        state: State::Active {
            app_id: S1_APP_ID.into(),
            workspace: Some(1),
        },
    };

    const S2_APP_ID: &str = "code";
    const S2_START: i64 = 10;

    let s2 = Session {
        start: S2_START,
        end: 20,
        state: State::Active {
            app_id: S2_APP_ID.into(),
            workspace: Some(2),
        },
    };

    // Those aren't present in any group
    let s3 = Session {
        start: 20,
        end: 30,
        state: State::Active {
            app_id: "steam".into(),
            workspace: Some(3),
        },
    };
    let s4 = Session {
        start: 30,
        end: 40,
        state: State::Idle,
    };

    // 2. Defining groups
    let dev_group = SessionSelector {
        app_ids: vec![S2_APP_ID.into()],
        workspaces: vec![2],
    };
    let browser_group = SessionSelector {
        app_ids: vec![S1_APP_ID.into()],
        workspaces: vec![],
    };

    // 3. Grouping sessions
    let grouped = group_sessions(
        vec![s1, s2, s3, s4],                        // sessions
        &[dev_group.clone(), browser_group.clone()], // groups
    );

    // 4. Assertments
    let first_group = grouped.get(&Some(dev_group.clone())).unwrap();
    assert_eq!(first_group.len(), 1, "Should be only one session");
    assert_eq!(first_group[0].start, S2_START);

    let second_group = grouped.get(&Some(browser_group.clone())).unwrap();
    assert_eq!(second_group.len(), 1, "Should be only one session");
    assert_eq!(second_group[0].start, S1_START);

    assert_eq!(
        grouped.get(&None).unwrap().len(),
        2,
        "Should be two omitted sessions"
    );
}
