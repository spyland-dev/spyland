/*
 *  spyland-cli — command line interface for spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

use self::TimeDivision::{Daily, Monthly, Weekly};
use crate::{
    commands::timestats::{TimeData, TimeEntry},
    config::Theme,
    utils::{duration_color, human_duration, query_sessions},
};
use anyhow::Result;
use iocraft::prelude::*;
use spyland_core::State;
use std::{
    collections::{BTreeMap, HashMap},
    iter,
};
use time::{
    Date, Duration, Month, OffsetDateTime, Time, UtcOffset, ext::NumericalDuration,
    format_description,
};

#[derive(Clone)]
pub struct DividedTimeData {
    pub total_screen_time: i64,
    pub idle_time: i64,
}

#[derive(Clone)]
pub enum TimeDivision {
    Daily,
    Weekly,
    Monthly,
}

impl TimeDivision {
    pub fn advanced_date_time(&self, dt: OffsetDateTime) -> Option<OffsetDateTime> {
        match &self {
            Daily => dt.checked_add(1.days()),
            Weekly => dt.checked_add(1.weeks()),
            Monthly => {
                use time::Month;

                let month = dt.month();

                if let Month::December = month {
                    dt.replace_year(dt.year() + 1)
                        .ok()?
                        .replace_month(Month::January)
                } else {
                    dt.replace_month(month.next())
                }
                .ok()
            }
        }
    }

    pub fn evaluate_date_bounds(&self, target: Date) -> Result<(Date, Date)> {
        let result = match self {
            TimeDivision::Daily => {
                let days_from_monday = target.weekday().number_days_from_monday() as i64;
                let monday = target - Duration::days(days_from_monday);
                let saturday = monday + Duration::days(6);

                (monday, saturday)
            }
            TimeDivision::Weekly => (target.replace_day(1)?, {
                let year = if target.month() == Month::December {
                    target.year() + 1
                } else {
                    target.year()
                };
                let month = target.month().next();

                // The last day of the current month.
                Date::from_calendar_date(year, month, 1)?
                    .previous_day()
                    .unwrap()
            }),
            TimeDivision::Monthly => (
                Date::from_calendar_date(target.year(), Month::January, 1)?,
                target,
            ),
        };

        Ok(result)
    }
}

impl std::str::FromStr for TimeDivision {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> std::prelude::v1::Result<Self, Self::Err> {
        match s {
            "daily" => Ok(Daily),
            "1" => Ok(Daily),
            "weekly" => Ok(Weekly),
            "7" => Ok(Weekly),
            "monthly" => Ok(Monthly),
            "30" => Ok(Monthly),
            _ => anyhow::bail!("Unrecognized format"),
        }
    }
}

#[allow(clippy::from_over_into)]
impl Into<clap::builder::OsStr> for TimeDivision {
    fn into(self) -> clap::builder::OsStr {
        match self {
            Daily => "daily",
            Weekly => "weekly",
            Monthly => "monthly",
        }
        .into()
    }
}

pub async fn divide_time(
    from: i64,
    to: i64,
    time_division: TimeDivision,
) -> Result<HashMap<i64, DividedTimeData>> {
    let offset = UtcOffset::current_local_offset()?;

    let date = OffsetDateTime::from_unix_timestamp(from)?
        .to_offset(offset)
        .date();
    let mut dtd = HashMap::new();

    let mut start = date.with_time(Time::MIDNIGHT).assume_offset(offset);
    let mut end = start;

    loop {
        end = time_division.advanced_date_time(end).unwrap();

        let s = start.unix_timestamp();
        let e = end.unix_timestamp();

        if s > to {
            break;
        }

        let sessions = query_sessions(s, e, None).await?;

        let mut total_screen_time = 0;
        let mut idle_time = 0;

        for session in &sessions {
            match session.state {
                State::Active { .. } => total_screen_time += session.end - session.start,
                State::Idle => idle_time += session.end - session.start,
            }
        }

        if total_screen_time > 0 {
            dtd.insert(
                s,
                DividedTimeData {
                    total_screen_time,
                    idle_time,
                },
            );
        }

        start = time_division.advanced_date_time(start).unwrap();
    }

    Ok(dtd)
}

pub fn overview(
    from: i64,
    to: i64,
    time_data: TimeData,
    dtd_hmap: HashMap<i64, DividedTimeData>,
    time_division: TimeDivision,
    theme: Theme,
) -> Result<()> {
    let offset = UtcOffset::current_local_offset()?;

    let format = format_description::parse("[day] [month repr:long] [year]")?;
    let short_format = match time_division {
        Daily => format_description::parse("[weekday repr:short] [day] [month repr:short]"),
        Weekly => format_description::parse("[week_number]. [day] [month repr:short]"),
        Monthly => format_description::parse("[month repr:long]"),
    }?;

    let from_dt = OffsetDateTime::from_unix_timestamp(from)?.to_offset(offset);
    let to_dt = OffsetDateTime::from_unix_timestamp(to)?.to_offset(offset);

    let expected_elements = match time_division {
        Daily => 7,
        Weekly => 4,
        Monthly => 12 + dtd_hmap.len(), // needed because of some dumb reason i cant even understand
    };

    let dtd_vec = dtd_hmap
        .into_iter()
        .map(Some)
        .chain(iter::repeat(None))
        .take(expected_elements)
        .enumerate();

    let mut dtd_btmap = BTreeMap::new();

    for (i, sdtd) in dtd_vec {
        let (key, value) = match sdtd {
            Some((start, dtd)) => (start, Some(dtd)),
            None => {
                let start = match time_division {
                    Daily => from_dt
                        .date()
                        .checked_add(Duration::days(i as i64))
                        .unwrap(),
                    Weekly => from_dt
                        .date()
                        .checked_add(Duration::weeks(i as i64))
                        .unwrap(),
                    Monthly => Date::from_calendar_date(
                        from_dt.year(),
                        Month::January.nth_next(i as u8),
                        1,
                    )
                    .unwrap(),
                }
                .with_time(Time::MIDNIGHT)
                .assume_offset(offset)
                .unix_timestamp();

                (start, None)
            }
        };

        dtd_btmap.entry(key).or_insert(value);
    }

    element! {
        View(
            width: 100pct,
            flex_direction: FlexDirection::Column,
            gap: 1,
            padding_left: 3,
            padding_right: 3
        ) {
            MixedText(contents: vec![
                MixedTextContent::new("From "),
                MixedTextContent::new(from_dt.format(&format)?)
                    .color(theme.date_color)
                    .weight(Weight::Bold),
                MixedTextContent::new(" to "),
                MixedTextContent::new(to_dt.format(&format)?)
                    .color(theme.date_color)
                    .weight(Weight::Bold),
            ], align: TextAlign::Center)

            View(flex_grow: 1.0_f32, align_items: AlignItems::Center) {
                #(
                    dtd_btmap.into_iter().map(|(start, dtd)| {
                        let date = OffsetDateTime::from_unix_timestamp(start)
                            .unwrap()
                            .to_offset(offset)
                            .format(&short_format)
                            .unwrap();

                        match dtd {
                            Some(DividedTimeData { total_screen_time, idle_time }) => {
                                let divisor = match time_division {
                                    Daily => 1,
                                    Weekly => 3,
                                    Monthly => 6,
                                };
                                let tst_height = total_screen_time / 60 / 60 / divisor;
                                let idt_height = idle_time / 60 / 60 / divisor;

                                element! {
                                    View(
                                        flex_grow: 1.0_f32,
                                        height: 100pct,
                                        flex_direction: FlexDirection::Column,
                                        align_items: AlignItems::Center,
                                        justify_content: JustifyContent::FlexEnd,
                                    ) {
                                        View(
                                            height: Size::Length(tst_height as u32),
                                            min_height: 1,
                                            width: 15pct,
                                            background_color: Color::Blue
                                        )
                                        View(
                                            height: Size::Length(idt_height as u32),
                                            width: 15pct,
                                            background_color: Color::Grey
                                        )

                                        Text(content: date, weight: Weight::Bold)
                                    }
                                }
                            }
                            None => {
                                element! {
                                    View(
                                        flex_grow: 1.0_f32,
                                        height: 100pct,
                                        flex_direction: FlexDirection::Column,
                                        align_items: AlignItems::Center,
                                        justify_content: JustifyContent::FlexEnd,
                                    ) {
                                        View(
                                            height: 1,
                                            width: 15pct,
                                            background_color: Color::DarkGrey,
                                        )

                                        Text(content: date, color: Color::DarkGrey, weight: Weight::Bold)
                                    }
                                }
                            }
                        }
                    })
                )
            }

            View(flex_grow: 1.0_f32) {
                #(
                    time_data.entries.iter().map(|TimeEntry { state, duration, group, alias }| {
                        let percent = (*duration as f32) / (time_data.total_screen_time as f32) * 100.0_f32;

                        let color = match (alias, group) {
                            (Some(a), _) => a.color,
                            (None, Some(g)) => g.color,
                            (None, None) => None,
                        }.unwrap_or(Color::Grey);

                        let name = match (state, alias) {
                            (State::Active { app_id, .. }, None) if (app_id.len() as f32) < percent => app_id,
                            (State::Active { .. }, Some(a)) if (a.name.len() as f32) < percent => &a.name,
                            (_, _) => "",
                        };

                        element! {
                            View(
                                width: Size::Percent(percent),
                                background_color: color,
                                flex_direction: FlexDirection::Column,
                                justify_content: JustifyContent::Center,
                            ) {
                                Text(
                                    content: name,
                                    color: Color::Black,
                                    weight: Weight::Bold,
                                    align: TextAlign::Center,
                                )
                            }
                        }
                    })
                )
            }


            View(flex_grow: 1.0_f32) {
                View(flex_direction: FlexDirection::Column) {
                    Text(content: "Most used applications:")
                    #(
                        time_data.entries
                            .iter()
                            .take(5)
                            .enumerate()
                            .map(
                                |(index, TimeEntry { state, duration, alias, .. })| {
                                    let name = match (state, alias) {
                                        (State::Active { app_id, .. }, None) => app_id,
                                        (State::Active { .. }, Some(a)) => &a.name,
                                        (_, _) => "",
                                    };

                                    element! {
                                        MixedText(contents: vec![
                                            MixedTextContent::new(format!("{}. ", index + 1)),
                                            MixedTextContent::new(name)
                                                .color(alias
                                                    .clone()
                                                    .and_then(|a| a.color)
                                                    .unwrap_or(theme.app_name_color)
                                                )
                                                .weight(Weight::Bold),
                                            MixedTextContent::new(format!(" ({})", human_duration(*duration)))
                                                .color(
                                                    duration_color(
                                                        *duration,
                                                        theme.timestats_total_time_sensitivity * 60
                                                    )
                                                )
                                            ]
                                        )
                                    }
                                }
                            )
                    )
                }

                View(
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0_f32,
                    align_items: AlignItems::End,
                ) {
                    Text(content: "Top groups time:")
                    #(
                        time_data.groups_time
                            .iter()
                            .take(5)
                            .enumerate()
                            .map(
                                |(index, (group, duration))| element! {
                                    MixedText(contents: vec![
                                        MixedTextContent::new(format!("{}. ", index + 1)),

                                        MixedTextContent::new(&group.name)
                                            .color(group.color.unwrap_or(Color::Grey))
                                            .weight(Weight::Bold),

                                        MixedTextContent::new(format!(" ({})", human_duration(*duration)))
                                            .color(
                                                duration_color(
                                                    *duration,
                                                    theme.timestats_total_time_sensitivity * 60
                                                )
                                            )
                                        ]
                                    )
                                }
                            )
                    )
                }
            }
        }
    }.print();

    Ok(())
}
