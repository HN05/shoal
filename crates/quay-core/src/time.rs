//! Times as the view models show them.
use shoal_protocol::time::UnixTime;

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const WEEK: i64 = 7 * DAY;
const MONTH: i64 = 30 * DAY;
const YEAR: i64 = 365 * DAY;

/// How long before `now` `then` was, in its largest whole unit, such as
/// `5m` or `3d`; `now` for less than a minute or a time after `now`.
pub(crate) fn ago(then: UnixTime, now: UnixTime) -> String {
    let seconds = now.seconds().saturating_sub(then.seconds());
    let (count, unit) = match seconds {
        ..MINUTE => return "now".to_owned(),
        MINUTE..HOUR => (seconds / MINUTE, "m"),
        HOUR..DAY => (seconds / HOUR, "h"),
        DAY..WEEK => (seconds / DAY, "d"),
        WEEK..MONTH => (seconds / WEEK, "w"),
        MONTH..YEAR => (seconds / MONTH, "mo"),
        _ => (seconds / YEAR, "y"),
    };
    format!("{count}{unit}")
}

/// [`ago`] as a phrase, such as `5m ago` or `just now`.
pub(crate) fn ago_phrase(then: UnixTime, now: UnixTime) -> String {
    match ago(then, now).as_str() {
        "now" => "just now".to_owned(),
        text => format!("{text} ago"),
    }
}

#[cfg(test)]
mod tests;
