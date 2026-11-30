//! A time broken down into calendar fields, which libc computes on Unix.
//! Other platforms, such as wasm32 in a browser, have no time zone database
//! here, so their times show as Unix seconds.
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
    /// The time in UTC, or `None` when the platform cannot convert it.
    pub(crate) fn utc(time: UnixTime) -> Option<Self> {
        platform::utc(time)
    }

    /// The time in the local time zone, or `None` when the platform cannot
    /// convert it.
    pub(crate) fn local(time: UnixTime) -> Option<Self> {
        platform::local(time)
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

#[cfg(unix)]
mod platform {
    use super::Calendar;
    use crate::UnixTime;

    pub(super) fn utc(time: UnixTime) -> Option<Calendar> {
        // Infer the ABI type from gmtime_r; libc deprecates its musl time_t alias.
        let time = time.seconds() as _;
        // SAFETY: gmtime_r writes only into the zeroed `tm` passed to it.
        let tm = unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            (!libc::gmtime_r(&time, &mut tm).is_null()).then_some(tm)
        }?;
        Some(calendar(&tm))
    }

    pub(super) fn local(time: UnixTime) -> Option<Calendar> {
        let time = time.seconds() as _;
        // SAFETY: localtime_r writes only into the zeroed `tm` passed to it.
        let tm = unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            (!libc::localtime_r(&time, &mut tm).is_null()).then_some(tm)
        }?;
        Some(calendar(&tm))
    }

    fn calendar(tm: &libc::tm) -> Calendar {
        Calendar {
            year: i64::from(tm.tm_year) + 1900,
            month: i64::from(tm.tm_mon) + 1,
            day: i64::from(tm.tm_mday),
            hour: i64::from(tm.tm_hour),
            minute: i64::from(tm.tm_min),
            second: i64::from(tm.tm_sec),
        }
    }
}

#[cfg(not(unix))]
mod platform {
    use super::Calendar;
    use crate::UnixTime;

    pub(super) fn utc(_: UnixTime) -> Option<Calendar> {
        None
    }

    pub(super) fn local(_: UnixTime) -> Option<Calendar> {
        None
    }
}
