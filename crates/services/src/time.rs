//! Times as the services write them.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Deserializer, de::IgnoredAny};

const DAY: i64 = 86_400;

/// A time in an answer: RFC 3339, or milliseconds since 1970 at Data Center. None if it is missing or can't be read, which is no reason to
/// lose the rest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct When(pub(crate) Option<SystemTime>);

impl When {
    /// The time, or 1970, which no reader takes for something new.
    pub(crate) fn or_long_ago(self) -> SystemTime {
        self.0.unwrap_or(UNIX_EPOCH)
    }

    /// Whole seconds from one to the other.
    pub(crate) fn seconds_to(self, end: Self) -> Option<u64> {
        end.0?.duration_since(self.0?).ok().map(|time| time.as_secs())
    }
}

impl<'de> Deserialize<'de> for When {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Told {
            Text(String),
            Milliseconds(i64),
            Other(IgnoredAny),
        }
        Ok(Self(match Told::deserialize(deserializer)? {
            Told::Text(text) => read(&text),
            Told::Milliseconds(count) => at(count.div_euclid(1000), u32::try_from(count.rem_euclid(1000)).unwrap_or(0) * 1_000_000),
            Told::Other(_) => None,
        }))
    }
}

/// Reads `2026-01-02T03:04:05.678+01:00`; the colon of the offset may be missing.
pub(crate) fn read(text: &str) -> Option<SystemTime> {
    let bytes = text.trim().as_bytes();
    let number = |from: usize, to: usize| {
        let digits = bytes.get(from..to)?;
        digits.iter().try_fold(0_i64, |sum, byte| byte.is_ascii_digit().then(|| sum * 10 + i64::from(byte - b'0')))
    };
    let is = |at: usize, what: &[u8]| bytes.get(at).is_some_and(|byte| what.contains(byte));
    if !(is(4, b"-") && is(7, b"-") && is(10, b"Tt ") && is(13, b":") && is(16, b":")) {
        return None;
    }
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month) || day < 1 || day > days_in(year, month) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut rest = bytes.get(19..)?;
    let mut nanos = 0;
    if let Some(after) = rest.strip_prefix(b".") {
        let length = after.iter().take_while(|byte| byte.is_ascii_digit()).count();
        if length == 0 {
            return None;
        }
        for place in 0..9 {
            nanos = nanos * 10 + after[..length].get(place).map_or(0, |byte| u32::from(byte - b'0'));
        }
        rest = &after[length..];
    }
    let offset = match rest {
        b"Z" | b"z" => 0,
        [sign @ (b'+' | b'-'), digits @ ..] => {
            let digit = |at: usize| digits.get(at).filter(|byte| byte.is_ascii_digit()).map(|byte| i64::from(byte - b'0'));
            let minutes_at = match digits.len() {
                5 if digits[2] == b':' => 3,
                4 => 2,
                _ => return None,
            };
            let (hours, minutes) = (digit(0)? * 10 + digit(1)?, digit(minutes_at)? * 10 + digit(minutes_at + 1)?);
            if hours > 23 || minutes > 59 {
                return None;
            }
            (hours * 60 + minutes) * if *sign == b'-' { -60 } else { 60 }
        }
        _ => return None,
    };
    at(days_from_1970(year, month, day) * DAY + hour * 3600 + minute * 60 + second - offset, nanos)
}

/// Writes a time as `2026-01-02T03:04:05Z`, for a question. What is older than 1970 becomes 1970.
pub(crate) fn write(time: SystemTime) -> String {
    let seconds = time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    // The year 9999 is the last this form can write.
    let seconds = i64::try_from(seconds).unwrap_or(i64::MAX).min(253_402_300_799);
    let (days, rest) = (seconds.div_euclid(DAY), seconds.rem_euclid(DAY));
    // The way back of `days_from_1970`: howardhinnant.github.io/date_algorithms.html, `civil_from_days`.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let of_era = shifted.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest / 60 % 60, rest % 60)
}

fn at(seconds: i64, nanos: u32) -> Option<SystemTime> {
    let length = Duration::from_secs(seconds.unsigned_abs());
    let whole = if seconds < 0 { UNIX_EPOCH.checked_sub(length)? } else { UNIX_EPOCH.checked_add(length)? };
    whole.checked_add(Duration::from_nanos(u64::from(nanos)))
}

fn days_in(year: i64, month: i64) -> i64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// `howardhinnant.github.io/date_algorithms.html`, `days_from_civil`.
fn days_from_1970(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn seconds(text: &str) -> Option<i64> {
        read(text).map(|time| match time.duration_since(UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_secs()).unwrap(),
            Err(before) => -i64::try_from(before.duration().as_secs()).unwrap(),
        })
    }

    #[test]
    fn times_of_every_service_are_read() {
        for (text, wanted) in [
            ("1970-01-01T00:00:00Z", 0),
            // GitHub, GitLab, Bitbucket.
            ("2020-01-20T17:42:40Z", 1_579_542_160),
            ("2020-01-20T09:42:40.000-08:00", 1_579_542_160),
            ("2021-09-20T09:06:12.300+03:00", 1_632_117_972),
            ("2019-05-10T06:48:25.305565+00:00", 1_557_470_905),
            ("2019-05-10 06:48:25+0000", 1_557_470_905),
            ("2000-02-29T00:00:00Z", 951_782_400),
            ("1969-12-31T23:59:59Z", -1),
        ] {
            assert_eq!(seconds(text), Some(wanted), "{text}");
        }
    }

    #[test]
    fn what_is_no_time_is_none() {
        for text in [
            "",
            "yesterday",
            "2020-01-20",
            "2020-13-20T17:42:40Z",
            "2021-02-29T00:00:00Z",
            "1900-02-29T00:00:00Z",
            "2020-01-20T24:00:00Z",
            "2020-01-20T17:42:40",
            "2020-01-20T17:42:40.Z",
            "2020-01-20T17:42:40+1",
            "2020-01-20T17:42:40+0a:00",
            "2020-01-20T17:42:40Zebra",
            "２０20-01-20T17:42:40Z",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
    }

    #[test]
    fn any_value_is_borne() {
        let when = |text: &str| serde_json::from_str::<When>(text).unwrap().0;
        assert_eq!(when("1359075920123"), Some(UNIX_EPOCH + Duration::from_millis(1_359_075_920_123)));
        assert_eq!(when("\"1970-01-01T00:00:01Z\""), Some(UNIX_EPOCH + Duration::from_secs(1)));
        for text in ["null", "true", "{\"a\":1}", "[1]", "1.5", "\"soon\""] {
            assert_eq!(when(text), None, "{text}");
        }
    }

    #[test]
    fn the_time_between_is_counted() {
        let when = |text| When(read(text));
        let (start, end) = (when("2020-01-20T17:42:40Z"), when("2020-01-20T17:44:39Z"));
        assert_eq!(start.seconds_to(end), Some(119));
        assert_eq!(end.seconds_to(start), None);
        assert_eq!(start.seconds_to(When(None)), None);
    }

    proptest! {
        #[test]
        fn what_is_written_is_read_again(seconds in 0_u64..253_402_300_800) {
            let time = UNIX_EPOCH + Duration::from_secs(seconds);
            prop_assert_eq!(read(&write(time)), Some(time));
        }

        #[test]
        fn nothing_makes_it_fall(text in "\\PC*", near in "[0-9]{4}-[0-9]{2}-[0-9]{2}[T ][0-9]{2}:[0-9]{2}:[0-9]{2}[.0-9Z+:-]{0,12}") {
            let _ = read(&text);
            let _ = read(&near);
        }
    }
}
