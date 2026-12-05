//! A time broken down into calendar fields.
use jiff::{Timestamp, tz::TimeZone};

use crate::UnixTime;

/// A date and time of day, with months and days counted from 1.
pub(crate) struct Calendar {
    pub(crate) year: i64,
    pub(crate) month: i64,
    pub(crate) day: i64,
    pub(crate) hour: i64,
    pub(crate) minute: i64,
    pub(crate) second: i64,
}

impl Calendar {
    /// The time in UTC, or `None` past the years a calendar holds.
    pub(crate) fn utc(time: UnixTime) -> Option<Self> {
        in_zone(time, TimeZone::UTC)
    }

    /// The time in the local time zone, or `None` where the system names
    /// none, such as wasm32 in a browser, or past the years a calendar holds.
    pub(crate) fn local(time: UnixTime) -> Option<Self> {
        in_zone(time, TimeZone::try_system().ok()?)
    }

    /// Days from 1970-01-01 to this date, so two dates subtract to the
    /// number of midnights between them whatever the UTC offset.
    pub(crate) fn civil_day(&self) -> i64 {
        // Howard Hinnant's days_from_civil, with years starting in March.
        let year = self.year - i64::from(self.month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year - era * 400;
        let day_of_year =
            (153 * (self.month + if self.month > 2 { -3 } else { 9 }) + 2) / 5 + self.day - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }
}

/// The fields of `time` in `zone`, or `None` past the range a calendar holds.
fn in_zone(time: UnixTime, zone: TimeZone) -> Option<Calendar> {
    let date = zone.to_datetime(Timestamp::from_second(time.seconds()).ok()?);
    Some(Calendar {
        year: date.year().into(),
        month: date.month().into(),
        day: date.day().into(),
        hour: date.hour().into(),
        minute: date.minute().into(),
        second: date.second().into(),
    })
}
