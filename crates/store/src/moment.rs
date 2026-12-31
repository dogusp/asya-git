//! Points in time as the files hold them.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const DAY: u64 = 24 * 60 * 60;

/// A point in time, to the second. In the files it is the number of seconds since 1970, in UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Moment(u64);

impl Moment {
    /// Now.
    #[must_use]
    pub fn now() -> Self {
        SystemTime::now().into()
    }

    /// The same for everything else that has to do with time. One this system can't hold counts as 1970.
    #[must_use]
    pub fn time(self) -> SystemTime {
        UNIX_EPOCH.checked_add(Duration::from_secs(self.0)).unwrap_or(UNIX_EPOCH)
    }

    /// For the name of a file: `20261231T101500Z`.
    pub(crate) fn for_a_name(self) -> String {
        let (year, month, day) = date(self.0 / DAY);
        let second = self.0 % DAY;
        format!("{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z", second / 3600, second / 60 % 60, second % 60)
    }
}

/// A time before 1970 counts as 1970.
impl From<SystemTime> for Moment {
    fn from(time: SystemTime) -> Self {
        Self(time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs())
    }
}

/// The date of a day since 1970, by the rules of the calendar: years are counted from March on, so that the day more of a leap year is the last.
fn date(days: u64) -> (u64, u64, u64) {
    const FOUR_CENTURIES: u64 = 146_097;
    // Days from 1 March of the year 0 to 1 January 1970.
    let days = days + 719_468;
    let day = days % FOUR_CENTURIES;
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 { (month + 3, 0) } else { (month - 9, 1) };
    (days / FOUR_CENTURIES * 400 + year + next, month, date)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right() {
        let name = |second| Moment(second).for_a_name();
        assert_eq!(name(0), "19700101T000000Z");
        assert_eq!(name(951_782_400), "20000229T000000Z");
        assert_eq!(name(951_868_799), "20000229T235959Z");
        assert_eq!(name(1_798_712_100), "20261231T101500Z");
        assert_eq!(name(4_107_542_400), "21000301T000000Z");
    }

    #[test]
    fn a_time_comes_back_to_the_second() {
        let time = UNIX_EPOCH + Duration::from_millis(1_798_712_100_900);
        assert_eq!(Moment::from(time).time(), UNIX_EPOCH + Duration::from_secs(1_798_712_100));
        assert_eq!(Moment::from(UNIX_EPOCH - Duration::from_secs(5)), Moment(0));
    }

    #[test]
    fn an_absurd_time_does_no_harm() {
        let _ = Moment(u64::MAX).time();
        let _ = Moment(u64::MAX).for_a_name();
    }
}
