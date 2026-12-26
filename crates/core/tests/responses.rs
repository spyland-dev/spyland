/*
 *  spyland-core — session tracking engine
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

mod common;
use common::*;
use spyland_core::{
    Event,
    manager::{Configuration, Response},
};

#[test]
fn event_active_window_responses() {
    let mut d = TestDriver::new();

    // 1.1. Create a new session
    let response = d.event(Event::ActiveWindowChanged(Some("kitty".to_string())));
    assert_eq!(
        response,
        Response::SessionCreated,
        "Response is not Handled"
    );

    // 1.2. Advance a time
    d.advance(5);
    d.flush();
    assert_eq!(
        d.mgr.sessions().len(),
        1,
        "Response received invalid information: Expected session to be saved"
    );

    const HIDDEN_APP_ID: &str = "firefox";

    // 2.1. Hide the application
    d.mgr.set_config(Configuration {
        ignored_applications: vec![HIDDEN_APP_ID.into()],
        ..Default::default()
    });

    // 2.2. Pass this app to active window event
    let response = d.event(Event::ActiveWindowChanged(Some(HIDDEN_APP_ID.into())));
    assert_eq!(
        response,
        Response::Ignored,
        "Expected response to be Ignored"
    );

    // 2.3. Advance a time
    d.advance(5);
    d.flush();
    assert_eq!(
        d.mgr.sessions().len(),
        1,
        "Response received invalid information: Expected session to be ignored"
    );
}

#[test]
fn event_workspace_response() {
    let mut d = TestDriver::new();

    const WORKSPACE: i32 = 1;


    const APP_ID: &str = "discord";

    d.event(Event::ActiveWindowChanged(Some(APP_ID.into())));
    d.advance(5);
    d.flush();

    assert_eq!(d.mgr.sessions().len(), 1, "Failed to save session");
    match &d.mgr.sessions()[0].state {
        State::Active { app_id, workspace } => {
            assert_eq!(app_id, APP_ID);
            assert_eq!(workspace.expect("Workspace was None"), WORKSPACE);
        }
        _ => panic!("Unexpected state"),
    };
    let response = d.event(Event::WorkspaceChanged(WORKSPACE));
    // WorkspaceChanged can only return Handled
    assert_eq!(response, Response::Handled, "Response is not Handled");
}

#[test]
fn event_idle_responses() {
    let mut d = TestDriver::new();

    // 1. Create an idle session
    let response = d.event(Event::Idle(true));
    assert_eq!(response, Response::Handled, "Expected Handled response");

    // 2. Flush it
    d.advance(5);
    d.flush();

    assert_eq!(d.mgr.sessions().len(), 1, "Session was not created");
    assert_eq!(
        d.mgr.sessions()[0].state,
        State::Idle,
        "Session is not idle"
    );

    let r = d.event(Event::Idle(true));
    assert_eq!(r, Response::Ignored, "Expected response to be Ignored");
    // 3. Idle while being idled
    let response = d.event(Event::Idle(true));
    assert_eq!(response, Response::Ignored, "Expected Ignored response");

    // 4. Natural unidling
    let response = d.event(Event::Idle(false));
    assert_eq!(response, Response::Handled, "Expected Handled response");
}

#[test]
fn event_idle_sessions_responses() {
    let mut d = TestDriver::new();

    // 1. Create a simple session
    d.event(Event::ActiveWindowChanged(Some("steam".into())));
    d.advance(5);
    d.flush();

    // 2. "Idle" the session
    let response = d.event(Event::Idle(true));
    assert_eq!(
        response,
        Response::SessionIdled(true),
        "Expected response to be Idled(true)"
    );

    // 3. "Unidle" the session
    let response = d.event(Event::Idle(false));
    assert_eq!(
        response,
        Response::SessionIdled(false),
        "Expected response to be Idled(false)"
    );
}

#[test]
fn event_tick_responses() {
    let mut d = TestDriver::new();

    // 1. Nothing to flush
    let r = d.event(Event::Tick);
    assert_eq!(r, Response::Ignored, "Expected response to be Ignored");

    d.event(Event::ActiveWindowChanged(Some("kitty".into())));

    // 2. Flush handled
    let r = d.event(Event::Tick);
    assert_eq!(r, Response::Handled, "Expected response to be Handled");
}
