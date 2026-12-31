//! When an object is there: S-57's fixed dates (`DATSTA`, `DATEND`) and yearly periods (`PERSTA`,
//! `PEREND`).
//!
//! S-52 does not show an object outside its dates unless the mariner asks (Presentation Library 4.0,
//! Part I, §10.4.1), so that a buoy that is lifted in winter is not looked for in winter. Tiles are cached and
//! archived, and cannot know the day they are looked at. They carry the dates as numbers, and a client that
//! wants the rule asks for a style of the day, whose layers compare them.

use njord_model::JsonObject;
use serde_json::{Value, json};

use crate::props::string_value;

/// The first and the last day of an object, as `YYYYMMDD` numbers.
const FROM: &str = "_DS";
const UNTIL: &str = "_DE";
/// The first and the last day of a period within one year, as `MMDD` numbers.
const SEASON_FROM: &str = "_PS";
const SEASON_UNTIL: &str = "_PE";
/// The same for a period that goes past New Year. It has props of its own because a filter cannot compare
/// one prop with another to find out which kind it has.
const WINTER_FROM: &str = "_WS";
const WINTER_UNTIL: &str = "_WE";

/// A calendar day, for [`filter`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Day {
    /// `YYYYMMDD`.
    number: i32,
}

impl Day {
    /// Parses `YYYYMMDD`; `None` when that is not a day of the calendar.
    pub fn parse(s: &str) -> Option<Day> {
        let number = digits(s, 8)?;
        let (year, month, day) = (number / 10_000, number / 100 % 100, number % 100);
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return None,
        };
        (1..=days).contains(&day).then_some(Day { number })
    }
}

/// Which end of an interval a date is. It decides what a date without a day, or without a month, means.
#[derive(Clone, Copy)]
enum End {
    First,
    Last,
}

/// The number of a string of exactly `len` digits.
fn digits(s: &str, len: usize) -> Option<i32> {
    (s.len() == len && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// `CCYYMMDD`, `CCYYMM` or `CCYY` as a `YYYYMMDD` number. A last day may be one the month does not have,
/// such as February 31, which compares as well.
fn full_date(s: &str, end: End) -> Option<i32> {
    let (day, month_and_day) = match end {
        End::First => (1, 101),
        End::Last => (31, 1231),
    };
    digits(s, 8)
        .or_else(|| Some(digits(s, 6)? * 100 + day))
        .or_else(|| Some(digits(s, 4)? * 10_000 + month_and_day))
}

/// `--MMDD` or `--MM`, a date of every year, as an `MMDD` number.
fn yearly_date(s: &str, end: End) -> Option<i32> {
    let s = s.strip_prefix("--")?;
    let day = match end {
        End::First => 1,
        End::Last => 31,
    };
    digits(s, 4).or_else(|| Some(digits(s, 2)? * 100 + day))
}

/// Adds the props [`filter`] reads to a feature with dates. A date that is not in one of S-57's forms is
/// left out, so that the object stays visible.
pub fn add_validity(props: &mut JsonObject) {
    let read = |key: &str| string_value(props, key);
    let (start, stop) = (read("PERSTA"), read("PEREND"));
    let from = read("DATSTA")
        .or_else(|| start.clone())
        .and_then(|s| full_date(&s, End::First));
    let until = read("DATEND")
        .or_else(|| stop.clone())
        .and_then(|s| full_date(&s, End::Last));
    let season_from = start.and_then(|s| yearly_date(&s, End::First));
    let season_until = stop.and_then(|s| yearly_date(&s, End::Last));
    let past_new_year = matches!((season_from, season_until), (Some(a), Some(b)) if a > b);
    let season = if past_new_year {
        [WINTER_FROM, WINTER_UNTIL]
    } else {
        [SEASON_FROM, SEASON_UNTIL]
    };
    for (key, value) in [
        (FROM, from),
        (UNTIL, until),
        (season[0], season_from),
        (season[1], season_until),
    ] {
        if let Some(value) = value {
            props.insert(key.into(), value.into());
        }
    }
}

/// The dates [`add_validity`] added to a feature, the same text for features that are there on the same days.
/// Empty for one without dates.
pub fn key(props: &JsonObject) -> String {
    [
        FROM,
        UNTIL,
        SEASON_FROM,
        SEASON_UNTIL,
        WINTER_FROM,
        WINTER_UNTIL,
    ]
    .iter()
    .filter_map(|key| Some(format!("{key}{};", props.get(*key)?)))
    .collect()
}

/// A MapLibre filter that lets through the features that are there on `day`, and those without dates.
///
/// It is in the old filter syntax, as all of the style's filters are: MapLibre does not take both in one.
pub fn filter(day: Day) -> Value {
    let month_and_day = day.number % 10_000;
    // A comparison with a prop that is missing is false, so nothing below hides an object without it.
    json!([
        "none",
        [">", FROM, day.number],
        ["<", UNTIL, day.number],
        [">", SEASON_FROM, month_and_day],
        ["<", SEASON_UNTIL, month_and_day],
        [
            "all",
            [">", WINTER_FROM, month_and_day],
            ["<", WINTER_UNTIL, month_and_day]
        ]
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Evaluates the operators [`filter`] uses, as MapLibre does.
    fn passes(filter: &Value, props: &JsonObject) -> bool {
        let f = filter.as_array().unwrap();
        let compare = |by: fn(&i64, &i64) -> bool| {
            props
                .get(f[1].as_str().unwrap())
                .is_some_and(|v| by(&v.as_i64().unwrap(), &f[2].as_i64().unwrap()))
        };
        match f[0].as_str().unwrap() {
            "none" => !f[1..].iter().any(|x| passes(x, props)),
            "all" => f[1..].iter().all(|x| passes(x, props)),
            ">" => compare(i64::gt),
            "<" => compare(i64::lt),
            other => panic!("{other}"),
        }
    }

    fn shown(dates: Value, day: &str) -> bool {
        let mut props = dates.as_object().unwrap().clone();
        add_validity(&mut props);
        passes(&filter(Day::parse(day).unwrap()), &props)
    }

    #[test]
    fn objects_are_shown_within_their_dates() {
        for (dates, day, expected) in [
            (json!({}), "20260704", true),
            (json!({"DATSTA": "20260704"}), "20260704", true),
            (json!({"DATSTA": "20260704"}), "20260703", false),
            (json!({"DATSTA": "202607"}), "20260701", true),
            (json!({"DATEND": "2026"}), "20261231", true),
            (json!({"DATEND": "2026"}), "20270101", false),
            (json!({"DATEND": "202602"}), "20260228", true),
            // A summer buoy.
            (
                json!({"PERSTA": "--0401", "PEREND": "--1031"}),
                "20260704",
                true,
            ),
            (
                json!({"PERSTA": "--0401", "PEREND": "--1031"}),
                "20261101",
                false,
            ),
            (
                json!({"PERSTA": "--0401", "PEREND": "--1031"}),
                "20260331",
                false,
            ),
            (
                json!({"PERSTA": "--04", "PEREND": "--10"}),
                "20261031",
                true,
            ),
            // Its winter replacement.
            (
                json!({"PERSTA": "--1101", "PEREND": "--0331"}),
                "20261224",
                true,
            ),
            (
                json!({"PERSTA": "--1101", "PEREND": "--0331"}),
                "20260101",
                true,
            ),
            (
                json!({"PERSTA": "--1101", "PEREND": "--0331"}),
                "20260704",
                false,
            ),
            // Both kinds of date apply.
            (
                json!({"DATEND": "2025", "PERSTA": "--0401", "PEREND": "--1031"}),
                "20260704",
                false,
            ),
            // An unreadable date hides nothing.
            (json!({"DATEND": "soon"}), "20260704", true),
        ] {
            assert_eq!(shown(dates.clone(), day), expected, "{dates} on {day}");
        }
    }

    #[test]
    fn only_days_of_the_calendar_parse() {
        for (day, ok) in [
            ("20261230", true),
            ("20280229", true),
            ("20260229", false),
            ("20261301", false),
            ("20260100", false),
            ("2026-1-1", false),
            ("+2026123", false),
        ] {
            assert_eq!(Day::parse(day).is_some(), ok, "{day}");
        }
    }
}
