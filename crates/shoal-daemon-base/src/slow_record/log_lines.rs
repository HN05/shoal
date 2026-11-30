//! The slow record's log lines, which a window limits.
use std::time::Duration;

use shoal_protocol::slow_units::SlowUnit;
use tokio::time::Instant;

/// How many log lines it writes per [`LOG_WINDOW`]; it counts the others.
pub(super) const LOGGED_PER_WINDOW: u32 = 10;
pub(super) const LOG_WINDOW: Duration = Duration::from_secs(60);

/// The log line of `slow`, with a count of the lines dropped before it.
pub(super) fn line(slow: &SlowUnit, dropped: u32) -> String {
    let mut line = format!("slow {} {} {:.1}ms", slow.kind, slow.subject, slow.total_ms);
    if let Some(space) = &slow.space {
        line += &format!(" for space {space}");
    }
    let kinds: Vec<String> = (slow.kinds.iter())
        .map(|time| format!("{} {:.1}ms", time.kind, time.ms))
        .collect();
    if !kinds.is_empty() {
        line += &format!(": {}", kinds.join(", "));
    }
    if let Some(step) = slow.steps.first() {
        line += &format!("; slowest {} {} {:.1}ms", step.kind, step.source, step.ms);
    }
    if dropped > 0 {
        line += &format!(" ({dropped} slow units not logged before it)");
    }
    line
}

/// How many log lines the current window has written, and how many slow
/// units since the last line went unlogged.
#[derive(Default)]
pub(super) struct LogLimit {
    window: Option<Instant>,
    written: u32,
    dropped: u32,
}

impl LogLimit {
    /// Whether a line may be written `now`, with the count of those dropped
    /// since the last one, which it then resets.
    pub(super) fn admit(&mut self, now: Instant) -> Option<u32> {
        let window = *self.window.get_or_insert(now);
        if now.duration_since(window) >= LOG_WINDOW {
            self.window = Some(now);
            self.written = 0;
        }
        if self.written == LOGGED_PER_WINDOW {
            self.dropped += 1;
            return None;
        }
        self.written += 1;
        Some(std::mem::take(&mut self.dropped))
    }
}
