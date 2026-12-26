/*
 *  spyland-cli — command line interface for spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

use std::str::FromStr;

use anyhow::Result;
use iocraft::prelude::Color;
use spyland_core::Session;
use spyland_lib::db::{Database, QueryFilter};
use time::{
    Date, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset, Weekday, format_description,
};

pub fn duration_color(seconds: i64, sensitivity: u64) -> Color {
    assert_ne!(sensitivity, 0, "`sensitivity` can not be zero.");
    let seconds: u64 = seconds
        .try_into()
        .expect("`seconds` can not be less than zero.");

    let seconds = seconds.clamp(0, sensitivity * 2);
    let (r, g) = if seconds <= sensitivity {
        ((seconds * 255 / sensitivity) as u8, 255)
    } else {
        (
            255,
            (255 - (seconds - sensitivity) * 255 / sensitivity) as u8,
        )
    };

    Color::Rgb { r, g, b: 0 }
}

pub fn time_color(time: OffsetDateTime) -> Color {
    const KEYFRAMES: [(u16, (u8, u8, u8)); 7] = [
        (0, (78, 101, 151)),
        (7 * 60, (222, 202, 141)),
        (12 * 60, (232, 231, 160)),
        (15 * 60, (224, 185, 73)),
        (18 * 60, (242, 124, 75)),
        (20 * 60, (91, 111, 164)),
        (24 * 60, (78, 101, 151)),
    ];

    let minute = u16::from(time.hour()) * 60 + u16::from(time.minute());
    let interval = KEYFRAMES
        .windows(2)
        .find(|pair| minute >= pair[0].0 && minute <= pair[1].0)
        .unwrap();

    let (start_minute, (start_r, start_g, start_b)) = interval[0];
    let (end_minute, (end_r, end_g, end_b)) = interval[1];

    let elapsed = i32::from(minute - start_minute);
    let duration = i32::from(end_minute - start_minute);

    let interpolate = |start: u8, end: u8| {
        let start = i32::from(start);
        let difference = i32::from(end) - start;
        (start + difference * elapsed / duration) as u8
    };

    Color::Rgb {
        r: interpolate(start_r, end_r),
        g: interpolate(start_g, end_g),
        b: interpolate(start_b, end_b),
    }
}

pub fn parse_flexible_time(s: String, offset: UtcOffset) -> Result<i64> {
    let s = s.trim();

    if let Ok(timestamp) = s.parse::<i64>() {
        return Ok(timestamp);
    }

    if let Ok(odt) = OffsetDateTime::parse(s, &format_description::well_known::Rfc3339) {
        return Ok(odt.unix_timestamp());
    }

    let now = OffsetDateTime::now_utc().to_offset(offset);

    match s {
        "now" => return Ok(now.unix_timestamp()),
        "today" => {
            return Ok(now.replace_time(Time::MIDNIGHT).unix_timestamp());
        }
        "yesterday" => {
            return Ok(now
                .date()
                .previous_day()
                .unwrap()
                .with_time(Time::MIDNIGHT)
                .assume_offset(offset)
                .unix_timestamp());
        }
        _ => {}
    };

    if let Ok(w) = Weekday::from_str(s) {
        return Ok(Date::from_iso_week_date(now.year(), now.iso_week(), w)?
            .with_time(Time::MIDNIGHT)
            .assume_offset(offset)
            .unix_timestamp());
    }

    if let Ok(m) = Month::from_str(s) {
        return Ok(Date::from_calendar_date(now.year(), m, 1)?
            .with_time(Time::MIDNIGHT)
            .assume_offset(offset)
            .unix_timestamp());
    }

    let normalized = s.replace(['+', '_', 'T'], " ");

    let date_formats = [
        "[year]-[month]-[day]",
        "[year]/[month]/[day]",
        "[year].[month].[day]",
        "[month]-[day]-[year]",
        "[month]/[day]/[year]",
    ];

    let time_formats = [
        "[hour]:[minute]",
        "[hour]:[minute]:[second]",
        "[hour repr:12]:[minute] [period]",
        "[hour repr:12]:[minute]:[second] [period]",
    ];

    for date_fmt in date_formats {
        for time_fmt in time_formats {
            let fmt_string = format!("{date_fmt} {time_fmt}");
            if let Ok(format) = format_description::parse(&fmt_string)
                && let Ok(pdt) = PrimitiveDateTime::parse(&normalized, &format)
            {
                return Ok(pdt.assume_offset(offset).unix_timestamp());
            }
        }
    }

    for date_fmt in date_formats {
        if let Ok(format) = format_description::parse(date_fmt)
            && let Ok(date) = Date::parse(s, &format)
        {
            let pdt = PrimitiveDateTime::new(date, Time::MIDNIGHT);
            return Ok(pdt.assume_offset(offset).unix_timestamp());
        }
    }

    for time_fmt in time_formats {
        if let Ok(format) = format_description::parse(time_fmt)
            && let Ok(time) = Time::parse(s, &format)
        {
            let today = now.date();
            let pdt = PrimitiveDateTime::new(today, time);
            return Ok(pdt.assume_offset(offset).unix_timestamp());
        }
    }

    anyhow::bail!("Unsupported date/time format: '{s}'")
}

pub fn human_duration(seconds: i64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let seconds = seconds % 60;

    match (hours, minutes, seconds) {
        (0, 0, 0) => "0s".to_owned(),
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s}s"),
        (h, 0, 0) => format!("{h}h"),
        (h, m, 0) => format!("{h}h {m}m"),
        (h, m, s) => format!("{h}h {m}m {s}s"),
    }
}

pub async fn query_sessions(from: i64, to: i64, limit: Option<i64>) -> Result<Vec<Session>> {
    let db = Database::open_default().await?;

    let sessions_sql = match (from, to, limit) {
        (0, 0, None) => db.query_all().await?,
        (f, t, limit) => {
            db.query_filtered(QueryFilter {
                from: Some(f),
                to: Some(t),
                limit,
                ..Default::default()
            })
            .await?
        }
    };

    Ok(sessions_sql.into_iter().map(Session::from).collect())
}
