//! Dates and times: `today`, `now in "Asia/Dubai"`, `date "2026-12-04"`,
//! `time "2026-12-04 18:30" in "Asia/Dubai"`, `3 days`, `booking.starts + 2 hours`,
//! `days between start and end`, and fields like `.weekday` and `.hour`.
//!
//! A date is a day on the calendar, with no time and no zone. A time is a moment,
//! shown in a time zone: the same moment is 14:30 in UTC and 18:30 in Dubai, and
//! two times are equal when they are the same moment. Time zones come from the IANA
//! database built into Quill, so they work the same on every computer.
//!
//! `QUILL_NOW` fixes the clock, like `2026-12-04T10:00:00Z`, so tests and examples
//! that use `today` and `now` give the same answer every time.

use std::cmp::Ordering;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp, ZonedDateTime};

use crate::decimal::Decimal;
use crate::diagnostic::closest_match;
use crate::value::Value;

/// A unit of a duration, like the `days` of `3 days`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Second,
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Year,
}

impl Unit {
    /// `day` or `days`, and so on.
    pub fn from_word(word: &str) -> Option<Unit> {
        Some(match word {
            "second" | "seconds" => Unit::Second,
            "minute" | "minutes" => Unit::Minute,
            "hour" | "hours" => Unit::Hour,
            "day" | "days" => Unit::Day,
            "week" | "weeks" => Unit::Week,
            "month" | "months" => Unit::Month,
            "year" | "years" => Unit::Year,
            _ => return None,
        })
    }

    /// The word for `count` of this unit: `1 day`, `3 days`.
    pub fn word(self, count: i64) -> &'static str {
        let (one, many) = match self {
            Unit::Second => ("second", "seconds"),
            Unit::Minute => ("minute", "minutes"),
            Unit::Hour => ("hour", "hours"),
            Unit::Day => ("day", "days"),
            Unit::Week => ("week", "weeks"),
            Unit::Month => ("month", "months"),
            Unit::Year => ("year", "years"),
        };
        if count == 1 || count == -1 {
            one
        } else {
            many
        }
    }

    /// Days, weeks, months and years move a date. Hours, minutes and seconds need a time.
    pub fn moves_a_date(self) -> bool {
        matches!(self, Unit::Day | Unit::Week | Unit::Month | Unit::Year)
    }

    /// Whether `days between` and the like can count in this unit.
    pub fn counts_between(self) -> bool {
        matches!(self, Unit::Day | Unit::Hour | Unit::Minute | Unit::Second)
    }
}

/// What a date and time expression does. Its values come in order, as written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    /// `today`, or `today in ZONE`: the date now, in UTC or in that zone.
    Today,
    /// `now`, or `now in ZONE`: the time now, shown in UTC or in that zone.
    Now,
    /// `date TEXT`: a date written `2026-12-04`.
    Date,
    /// `time TEXT`, or `time TEXT in ZONE`: a time written `2026-12-04 18:30`.
    Time,
    /// `COUNT days`: a duration.
    Duration(Unit),
    /// `days between A and B`: whole days from A to B.
    Between(Unit),
    /// `TIME in ZONE`: the same moment, shown in another zone.
    InZone,
}

/// The fields a date has, and what they are.
pub const DATE_FIELDS: &[(&str, &str)] = &[
    ("year", "a number, like 2026"),
    ("month", "a number from 1 to 12"),
    ("day", "a number from 1 to 31"),
    ("weekday", "text, like \"Friday\""),
];

/// The fields a time has: a date's, and these.
pub const TIME_FIELDS: &[(&str, &str)] = &[
    ("hour", "a number from 0 to 23"),
    ("minute", "a number from 0 to 59"),
    ("second", "a number from 0 to 59"),
    ("date", "the date in the time's zone"),
    ("zone", "text, like \"Asia/Dubai\""),
];

/// The moment now: `QUILL_NOW` when it is set, otherwise the computer's clock.
pub fn now() -> Result<Timestamp, String> {
    match std::env::var("QUILL_NOW") {
        Ok(fixed) => fixed.trim().parse::<Timestamp>().map_err(|_| {
            format!(
                "QUILL_NOW is {fixed:?}, which isn't a moment Quill can read.\n\
                 Write it with its offset, like QUILL_NOW=2026-12-04T10:00:00Z, \
                 or unset it to use the computer's clock."
            )
        }),
        Err(_) => Ok(Timestamp::now()),
    }
}

/// The time zone called `name`, like `Asia/Dubai` or `UTC`.
pub fn zone(name: &str) -> Result<TimeZone, String> {
    if let Ok(zone) = TimeZone::get(name) {
        return Ok(zone);
    }
    let known = jiff::tz::db().available();
    let names: Vec<String> = known.map(|name| name.as_str().to_string()).collect();
    let hint = match closest_match(name, names.iter().map(String::as_str)) {
        Some(close) => format!(" Did you mean \"{close}\"?"),
        None => String::new(),
    };
    Err(format!(
        "\"{name}\" isn't a time zone Quill knows.{hint}\n\
         Time zones are named by region and city, like \"Asia/Dubai\", \
         \"Europe/London\" or \"America/New_York\", or \"UTC\"."
    ))
}

/// A date written `2026-12-04`.
pub fn parse_date(text: &str) -> Result<Date, String> {
    let text = text.trim();
    let well_formed = text.len() == 10
        && text.char_indices().all(|(at, c)| {
            if at == 4 || at == 7 {
                c == '-'
            } else {
                c.is_ascii_digit()
            }
        });
    match text.parse::<Date>() {
        Ok(date) if well_formed => Ok(date),
        _ => Err(format!(
            "\"{text}\" isn't a date Quill can read.\n\
             Write a date as year-month-day, like \"2026-12-04\"."
        )),
    }
}

/// A time written `2026-12-04 18:30` or `2026-12-04 18:30:15`, on the clocks of `zone`
/// (UTC when there is none). With no zone, a time may also carry its own offset, like
/// `2026-12-04T18:30:00+04:00`, or its zone, like `...+04:00[Asia/Dubai]`.
pub fn parse_time(text: &str, zone_name: Option<&str>) -> Result<ZonedDateTime, String> {
    let text = text.trim();
    let wrong = || {
        format!(
            "\"{text}\" isn't a time Quill can read.\n\
             Write a time as year-month-day hour:minute, like \"2026-12-04 18:30\", \
             and its zone after in, like time \"2026-12-04 18:30\" in \"Asia/Dubai\"."
        )
    };
    let civil = text.replacen(' ', "T", 1);
    // After the date, a Z, an offset like +04:00, or a [zone] says where the clock is.
    // jiff would read such text as a local time and drop that part, so look first.
    let placed = civil
        .get(10..)
        .is_some_and(|rest| rest.contains(['Z', 'z', '+', '-', '[']));
    if placed {
        if zone_name.is_some() {
            return Err(format!(
                "\"{text}\" already says its offset or zone, so it can't take another with in.\n\
                 Write the time as it reads on a clock there, like time \"2026-12-04 18:30\" in \"Asia/Dubai\"."
            ));
        }
        if let Ok(zoned) = civil.parse::<ZonedDateTime>() {
            return Ok(zoned);
        }
        return match civil.parse::<Timestamp>() {
            Ok(moment) => Ok(moment.to_zoned_datetime(TimeZone::UTC)),
            Err(_) => Err(wrong()),
        };
    }
    if let Ok(local) = civil.parse::<jiff::civil::DateTime>() {
        // A local time needs `:` between the hour and minute, so `2026-12-04` alone
        // is refused rather than read as midnight.
        if !civil.contains(':') {
            return Err(wrong());
        }
        let zone = match zone_name {
            Some(name) => zone(name)?,
            None => TimeZone::UTC,
        };
        return local.to_zoned_datetime(zone).map_err(|_| wrong());
    }
    Err(wrong())
}

/// Runs a date and time expression on its values. An `Err` stops the program.
pub fn run(part: Part, args: Vec<Value>) -> Result<Value, String> {
    let text = |at: usize| match args.get(at) {
        Some(Value::Text(text)) => Ok(text.clone()),
        _ => Err(internal(
            "a date or time was given something that isn't text",
        )),
    };
    match part {
        Part::Today => {
            let zone = match args.first() {
                Some(_) => zone(&text(0)?)?,
                None => TimeZone::UTC,
            };
            Ok(Value::Date(now()?.to_zoned_datetime(zone).date()))
        }
        Part::Now => {
            let zone = match args.first() {
                Some(_) => zone(&text(0)?)?,
                None => TimeZone::UTC,
            };
            Ok(time(now()?.to_zoned_datetime(zone)))
        }
        Part::Date => Ok(Value::Date(parse_date(&text(0)?)?)),
        Part::Time => {
            let zone = match args.get(1) {
                Some(_) => Some(text(1)?),
                None => None,
            };
            Ok(time(parse_time(&text(0)?, zone.as_deref())?))
        }
        Part::Duration(unit) => {
            let count = match args.first() {
                Some(Value::Number(number)) => number.whole(),
                _ => None,
            };
            let count = count
                .and_then(|count| i64::try_from(count).ok())
                .ok_or_else(|| {
                    format!(
                        "A duration counts whole {}, but got {}.\n\
                     Write a whole number before the unit, like 3 days or 90 minutes.",
                        unit.word(2),
                        args.first().map(Value::written).unwrap_or_default()
                    )
                })?;
            Ok(Value::Duration { count, unit })
        }
        Part::Between(unit) => {
            let (Some(from), Some(to)) = (args.first(), args.get(1)) else {
                return Err(internal("between got fewer than two values"));
            };
            between(unit, from, to).map(|count| Value::Number(Decimal::from_int(i128::from(count))))
        }
        Part::InZone => match args.first() {
            Some(Value::Time(moment)) => Ok(time(moment.with_time_zone(zone(&text(1)?)?))),
            _ => Err(internal("in a zone was given something that isn't a time")),
        },
    }
}

fn time(moment: ZonedDateTime) -> Value {
    Value::Time(Box::new(moment))
}

/// How many whole `unit`s go from `from` to `to`. Negative when `to` is earlier.
pub fn between(unit: Unit, from: &Value, to: &Value) -> Result<i64, String> {
    match (from, to) {
        (Value::Date(from), Value::Date(to)) if unit == Unit::Day => {
            let days = from
                .until(*to)
                .map_err(|_| internal("days between dates too far apart"))?;
            Ok(i64::from(days.get_days()))
        }
        (Value::Time(from), Value::Time(to)) => {
            let seconds = to.timestamp().as_second() - from.timestamp().as_second();
            let size = match unit {
                Unit::Second => 1,
                Unit::Minute => 60,
                Unit::Hour => 3600,
                Unit::Day => 86_400,
                _ => return Err(internal("between counts in a unit it can't")),
            };
            Ok(seconds / size)
        }
        _ => Err(internal(
            "between was given values that aren't two dates or two times",
        )),
    }
}

/// `value + duration`, or `value - duration` when `negative`.
pub fn shift(value: &Value, count: i64, unit: Unit, negative: bool) -> Result<Value, String> {
    let count = if negative { -count } else { count };
    let too_far = || {
        format!(
            "{} {} from {} is further than Quill's calendar goes.\n\
             Dates go from the year -9999 to 9999.",
            count.abs(),
            unit.word(count),
            value.written()
        )
    };
    let span = match unit {
        Unit::Second => Span::new().try_seconds(count),
        Unit::Minute => Span::new().try_minutes(count),
        Unit::Hour => Span::new().try_hours(count),
        Unit::Day => Span::new().try_days(count),
        Unit::Week => Span::new().try_weeks(count),
        Unit::Month => Span::new().try_months(count),
        Unit::Year => Span::new().try_years(count),
    }
    .map_err(|_| too_far())?;
    match value {
        Value::Date(date) => date
            .checked_add(span)
            .map(Value::Date)
            .map_err(|_| too_far()),
        Value::Time(moment) => moment.checked_add(span).map(time).map_err(|_| too_far()),
        _ => Err(internal(
            "a duration was added to something that isn't a date or a time",
        )),
    }
}

/// The field `name` of a date or a time, like `.weekday` or `.hour`.
pub fn field(value: &Value, name: &str) -> Option<Value> {
    let number = |n: i64| Some(Value::Number(Decimal::from_int(i128::from(n))));
    match value {
        Value::Date(date) => match name {
            "year" => number(i64::from(date.year())),
            "month" => number(i64::from(date.month())),
            "day" => number(i64::from(date.day())),
            "weekday" => Some(Value::Text(weekday(date.weekday()).to_string())),
            _ => None,
        },
        Value::Time(moment) => match name {
            "hour" => number(i64::from(moment.hour())),
            "minute" => number(i64::from(moment.minute())),
            "second" => number(i64::from(moment.second())),
            "date" => Some(Value::Date(moment.date())),
            "zone" => Some(Value::Text(zone_name(moment))),
            other => field(&Value::Date(moment.date()), other),
        },
        _ => None,
    }
}

fn weekday(day: jiff::civil::Weekday) -> &'static str {
    use jiff::civil::Weekday;
    match day {
        Weekday::Monday => "Monday",
        Weekday::Tuesday => "Tuesday",
        Weekday::Wednesday => "Wednesday",
        Weekday::Thursday => "Thursday",
        Weekday::Friday => "Friday",
        Weekday::Saturday => "Saturday",
        Weekday::Sunday => "Sunday",
    }
}

/// `Asia/Dubai`, `UTC`, or an offset like `+04:00` for a zone with no name.
fn zone_name(moment: &ZonedDateTime) -> String {
    match moment.time_zone().iana_name() {
        Some(name) => name.to_string(),
        None => moment.strftime("%:z").to_string(),
    }
}

/// How `say` shows a time: `2026-12-04 18:30 Asia/Dubai`, with seconds when it has any.
pub fn show_time(moment: &ZonedDateTime) -> String {
    let clock = if moment.second() == 0 && moment.subsec_nanosecond() == 0 {
        moment.strftime("%Y-%m-%d %H:%M").to_string()
    } else {
        moment.strftime("%Y-%m-%d %H:%M:%S").to_string()
    };
    format!("{clock} {}", zone_name(moment))
}

/// A time as Quill source: `time "2026-12-04 18:30" in "Asia/Dubai"`.
pub fn written_time(moment: &ZonedDateTime) -> String {
    let clock = if moment.second() == 0 && moment.subsec_nanosecond() == 0 {
        moment.strftime("%Y-%m-%d %H:%M").to_string()
    } else {
        moment.strftime("%Y-%m-%d %H:%M:%S").to_string()
    };
    match moment.time_zone().iana_name() {
        Some("UTC") => format!("time \"{clock}\""),
        Some(name) => format!("time \"{clock}\" in \"{name}\""),
        None => format!("time \"{}\"", moment.strftime("%Y-%m-%dT%H:%M:%S%:z")),
    }
}

/// A time as JSON and in a database: `2026-12-04T18:30:00+04:00`, which every
/// language reads.
pub fn exchanged_time(moment: &ZonedDateTime) -> String {
    moment.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

/// Whether two dates or two times come in order. Times compare as moments.
pub fn compare(left: &Value, right: &Value) -> Option<Ordering> {
    match (left, right) {
        (Value::Date(left), Value::Date(right)) => Some(left.cmp(right)),
        (Value::Time(left), Value::Time(right)) => Some(left.timestamp().cmp(&right.timestamp())),
        (
            Value::Duration { count, unit },
            Value::Duration {
                count: other,
                unit: other_unit,
            },
        ) if unit == other_unit => Some(count.cmp(other)),
        _ => None,
    }
}

fn internal(what: &str) -> String {
    format!(
        "Quill made an internal mistake ({what}).\n\
         This is a bug in Quill, not in your code. Please report it."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> Value {
        Value::Date(parse_date(text).unwrap())
    }

    #[test]
    fn dates_and_times_are_read_as_written() {
        assert_eq!(date("2026-12-04").to_string(), "2026-12-04");
        assert!(parse_date("2026-13-01").is_err());
        assert!(parse_date("4/12/2026").is_err());
        assert!(parse_date("2026-12-4").is_err());
        let dubai = parse_time("2026-12-04 18:30", Some("Asia/Dubai")).unwrap();
        assert_eq!(show_time(&dubai), "2026-12-04 18:30 Asia/Dubai");
        assert_eq!(exchanged_time(&dubai), "2026-12-04T18:30:00+04:00");
        let utc = parse_time("2026-12-04T14:30:00Z", None).unwrap();
        assert_eq!(show_time(&utc), "2026-12-04 14:30 UTC");
        assert_eq!(
            compare(&time(dubai.clone()), &time(utc)),
            Some(Ordering::Equal)
        );
        assert!(parse_time("2026-12-04", None).is_err());
        assert!(parse_time("2026-12-04T18:30:00+04:00", Some("Asia/Dubai")).is_err());
        let zoned = parse_time("2026-12-04T18:30:00+04:00[Asia/Dubai]", None).unwrap();
        assert_eq!(
            written_time(&zoned),
            "time \"2026-12-04 18:30\" in \"Asia/Dubai\""
        );
    }

    #[test]
    fn a_misspelled_zone_suggests_the_one_meant() {
        let problem = zone("Asia/Dubay").unwrap_err();
        assert!(problem.starts_with(
            "\"Asia/Dubay\" isn't a time zone Quill knows. Did you mean \"Asia/Dubai\"?"
        ));
    }

    #[test]
    fn durations_move_dates_and_times() {
        let end_of_january = date("2026-01-31");
        assert_eq!(
            shift(&end_of_january, 1, Unit::Month, false)
                .unwrap()
                .to_string(),
            "2026-02-28"
        );
        assert_eq!(
            shift(&end_of_january, 3, Unit::Day, true)
                .unwrap()
                .to_string(),
            "2026-01-28"
        );
        let moment = time(parse_time("2026-12-04 23:30", Some("Asia/Dubai")).unwrap());
        assert_eq!(
            shift(&moment, 90, Unit::Minute, false).unwrap().to_string(),
            "2026-12-05 01:00 Asia/Dubai"
        );
        assert!(shift(&date("9999-12-31"), 1, Unit::Day, false).is_err());
    }

    #[test]
    fn between_counts_whole_units() {
        assert_eq!(
            between(Unit::Day, &date("2026-12-01"), &date("2026-12-25")),
            Ok(24)
        );
        assert_eq!(
            between(Unit::Day, &date("2026-12-25"), &date("2026-12-01")),
            Ok(-24)
        );
        let start = time(parse_time("2026-12-04 18:00", None).unwrap());
        let end = time(parse_time("2026-12-04 20:59", None).unwrap());
        assert_eq!(between(Unit::Hour, &start, &end), Ok(2));
        assert_eq!(between(Unit::Minute, &start, &end), Ok(179));
    }

    #[test]
    fn fields_name_the_parts() {
        let moment = time(parse_time("2026-12-04 18:30", Some("Asia/Dubai")).unwrap());
        assert_eq!(field(&moment, "weekday").unwrap().to_string(), "Friday");
        assert_eq!(field(&moment, "hour").unwrap().to_string(), "18");
        assert_eq!(field(&moment, "month").unwrap().to_string(), "12");
        assert_eq!(field(&moment, "date").unwrap().to_string(), "2026-12-04");
        assert_eq!(field(&moment, "zone").unwrap().to_string(), "Asia/Dubai");
        assert!(field(&moment, "colour").is_none());
    }
}
