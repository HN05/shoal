//! Timing lines for profiling Shoal itself. With `SHOAL_PROFILE=1`, a process
//! prints to stderr how long each of its daemon requests took; the daemon's
//! stderr is its log.
use std::{
    io::Write,
    sync::OnceLock,
    time::{Duration, Instant},
};

pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os(crate::env::PROFILE).is_some_and(|value| value == "1"))
}

/// Prints a `kind` timing line for `subject` when dropped.
pub struct Span {
    kind: &'static str,
    subject: String,
    started: Instant,
}

tokio::task_local! {
    /// The `kind subject` of the span whose work the task does, if any.
    static WITHIN: Option<String>;
}

/// A span for `subject`, or none when not profiling. Within the work of
/// another span, its subject names that span.
pub fn span(kind: &'static str, subject: impl FnOnce() -> String) -> Option<Span> {
    enabled().then(|| {
        let subject = match WITHIN.try_with(Option::clone).ok().flatten() {
            Some(outer) => format!("{} within {outer}", subject()),
            None => subject(),
        };
        Span {
            kind,
            subject,
            started: Instant::now(),
        }
    })
}

/// Do `work` as the work of `span`, so that the spans it opens on this task
/// name it. A task it spawns does work of its own.
pub async fn within<F: Future>(span: &Option<Span>, work: F) -> F::Output {
    let outer = (span.as_ref()).map(|span| format!("{} {}", span.kind, span.subject));
    WITHIN.scope(outer, work).await
}

impl Drop for Span {
    fn drop(&mut self) {
        line(self.kind, self.started.elapsed(), &self.subject);
    }
}

/// Print one `kind` timing line for `subject`.
pub fn line(kind: &str, elapsed: Duration, subject: &str) {
    let millis = elapsed.as_secs_f64() * 1000.0;
    // One write per line keeps concurrent tasks from interleaving within it.
    let text = format!("profile {kind} {millis:.1}ms {subject}\n");
    let _ = std::io::stderr().lock().write_all(text.as_bytes());
}
