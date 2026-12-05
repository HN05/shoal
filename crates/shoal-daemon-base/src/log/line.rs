//! A log line: the event's local time, level and message, with its fields.
use std::fmt;

use tracing::{Event, Subscriber};
use tracing_log::NormalizeEvent;
use tracing_subscriber::{
    fmt::{FmtContext, FormatEvent, FormatFields, format::Writer},
    registry::LookupSpan,
};

use crate::time::UnixTime;

/// The prefix of the targets of Shoal's own events, which each of its
/// crates' names starts with.
pub(super) const OWN_TARGETS: &str = "shoal";

/// Writes an event as `<local time> <LEVEL> <message> <field>=<value>…`,
/// naming the target of a library's event before its message.
pub(super) struct Line;

impl<S, N> FormatEvent<S, N> for Line
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        context: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        // A record of the `log` crate names its own target only once normalized.
        let normalized = event.normalized_metadata();
        let metadata = normalized.as_ref().unwrap_or_else(|| event.metadata());
        let now = UnixTime::now().local_seconds();
        write!(writer, "{now} {} ", metadata.level())?;
        if !metadata.target().starts_with(OWN_TARGETS) {
            write!(writer, "{}: ", metadata.target())?;
        }
        context.format_fields(writer.by_ref(), event)?;
        writer.write_char('\n')
    }
}
