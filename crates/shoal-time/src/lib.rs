//! The wall-clock timestamp type the Shoal crates share, distinct from
//! monotonic durations and deadlines.
mod calendar;

use calendar::Calendar;
use std::{
    fmt,
    ops::{Add, Sub},
    str::FromStr,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A wall-clock time in whole Unix seconds, a JSON number and an SQLite
/// INTEGER on the wire and on disk.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(transparent)]
pub struct UnixTime(i64);

impl UnixTime {
    pub const EPOCH: Self = Self(0);
    /// The latest representable time, for a deadline that never comes.
    pub const MAX: Self = Self(i64::MAX);

    /// The current time, or the epoch when the clock is before it.
    pub fn now() -> Self {
        Self::from_system_time(SystemTime::now())
    }

    pub const fn from_seconds(seconds: i64) -> Self {
        Self(seconds)
    }

    /// The whole Unix seconds, for arithmetic in other units of time.
    pub const fn seconds(self) -> i64 {
        self.0
    }

    /// The whole seconds of `time`, or the epoch for a time before it.
    pub fn from_system_time(time: SystemTime) -> Self {
        Self::EPOCH + time.duration_since(UNIX_EPOCH).unwrap_or_default()
    }

    /// This time on the system clock, as file times take it.
    pub fn system_time(self) -> SystemTime {
        let seconds = Duration::from_secs(self.0.unsigned_abs());
        if self.0 < 0 {
            UNIX_EPOCH - seconds
        } else {
            UNIX_EPOCH + seconds
        }
    }

    /// How long after `earlier` this is, or zero when it is not later.
    pub fn duration_since(self, earlier: Self) -> Duration {
        Duration::from_secs(self.0.saturating_sub(earlier.0).try_into().unwrap_or(0))
    }

    /// How far apart this and `other` are, whichever is later.
    pub fn abs_diff(self, other: Self) -> Duration {
        Duration::from_secs(self.0.abs_diff(other.0))
    }

    /// `YYYY-MM-DD HH:MM` in the local time zone.
    pub fn local_minutes(self) -> String {
        self.local(false)
    }

    /// `YYYY-MM-DD HH:MM:SS` in the local time zone.
    pub fn local_seconds(self) -> String {
        self.local(true)
    }

    /// When this happened, read at `now`: `HH:MM` on the same local day,
    /// otherwise the whole days, weeks, months or years since that day, such
    /// as `1 day ago` or `3 weeks ago`. A time after `now` shows its time.
    pub fn local_ago(self, now: Self) -> String {
        let (Some(then), Some(today)) = (Calendar::local(self), Calendar::local(now)) else {
            return self.to_string();
        };
        match today.civil_day() - then.civil_day() {
            ..=0 => format!("{:02}:{:02}", then.hour, then.minute),
            days => days_ago(days),
        }
    }

    /// `YYYY-MM-DDTHH:MM:SSZ`, RFC 3339 in UTC, as protocols that read a
    /// timestamp as text take it, or `None` past the years a calendar
    /// holds.
    pub fn utc_rfc3339(self) -> Option<String> {
        let utc = Calendar::utc(self)?;
        Some(format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            utc.year, utc.month, utc.day, utc.hour, utc.minute, utc.second
        ))
    }

    /// The time an RFC 3339 timestamp names, in whole seconds, as agent
    /// tools write it; `None` for other text.
    pub fn from_rfc3339(text: &str) -> Option<Self> {
        let timestamp: jiff::Timestamp = text.parse().ok()?;
        Some(Self(timestamp.as_second()))
    }

    fn local(self, with_seconds: bool) -> String {
        let Some(local) = Calendar::local(self) else {
            return self.to_string();
        };
        let minutes = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            local.year, local.month, local.day, local.hour, local.minute
        );
        if with_seconds {
            format!("{minutes}:{:02}", local.second)
        } else {
            minutes
        }
    }
}

/// Whole seconds later, saturating at [`UnixTime::MAX`].
impl Add<Duration> for UnixTime {
    type Output = Self;

    fn add(self, duration: Duration) -> Self {
        Self(self.0.saturating_add(whole_seconds(duration)))
    }
}

/// Whole seconds earlier, saturating at the earliest representable time.
impl Sub<Duration> for UnixTime {
    type Output = Self;

    fn sub(self, duration: Duration) -> Self {
        Self(self.0.saturating_sub(whole_seconds(duration)))
    }
}

/// The seconds as a number, as a fallback where no local time can be shown.
impl fmt::Display for UnixTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The seconds as [`Display`](fmt::Display) writes them, such as in a
/// picker's row.
impl FromStr for UnixTime {
    type Err = std::num::ParseIntError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(Self)
    }
}

#[cfg(feature = "rusqlite")]
impl rusqlite::types::ToSql for UnixTime {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        self.0.to_sql()
    }
}

#[cfg(feature = "rusqlite")]
impl rusqlite::types::FromSql for UnixTime {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        i64::column_result(value).map(Self)
    }
}

fn whole_seconds(duration: Duration) -> i64 {
    i64::try_from(duration.as_secs()).unwrap_or(i64::MAX)
}

/// A positive number of calendar days in the largest whole unit.
fn days_ago(days: i64) -> String {
    let (count, unit) = match days {
        ..7 => (days, "day"),
        7..30 => (days / 7, "week"),
        30..365 => (days / 30, "month"),
        _ => (days / 365, "year"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests;
