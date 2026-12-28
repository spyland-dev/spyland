/*
 *  spyland-cli — command line interface for spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

use iocraft::Color;
use serde::{Deserialize, Serialize};
use spyland_core::analytics::SessionSelector;
use spyland_lib::config::ConfigSection;

#[derive(Serialize, Deserialize, Clone, Hash, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    // pub icon: String,
    pub color: Option<Color>,

    #[serde(flatten)]
    pub selector: SessionSelector,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Alias {
    pub name: String,
    pub color: Option<Color>,

    pub app_ids: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub sort_ascending: bool,
    pub sort_by_time: bool,
    pub display_workspace: bool,

    pub theme: Theme,
    pub groups: Vec<Group>,
    pub aliases: Vec<Alias>,
}

impl ConfigSection for Config {
    const SECTION: &'static str = "frontend.cli";
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub timeline_color: Color,
    pub date_color: Color,

    pub app_name_color: Color,
    pub idle_session_color: Color,

    pub timeline_session_duration_sensitivity: u64,
    pub timestats_total_time_sensitivity: u64,
    pub timestats_idle_time_sensitivity: u64,

    pub status_good: Color,
    pub status_warning: Color,
    pub status_error: Color,
    pub status_additional_message: Color,
    pub status_unreachable: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            timeline_color: Color::Blue,
            date_color: Color::Cyan,
            app_name_color: Color::DarkCyan,
            idle_session_color: Color::DarkGrey,
            timeline_session_duration_sensitivity: 30,
            timestats_total_time_sensitivity: 6 * 60,
            timestats_idle_time_sensitivity: 4 * 60,
            status_good: Color::Green,
            status_error: Color::Red,
            status_warning: Color::Yellow,
            status_additional_message: Color::DarkBlue,
            status_unreachable: Color::DarkGrey,
        }
    }
}
impl Default for Config {
    fn default() -> Self {
        Self {
            sort_ascending: true,
            sort_by_time: true,
            display_workspace: false,
            theme: Theme::default(),
            groups: Vec::new(),
            aliases: Vec::new(),
        }
    }
}
