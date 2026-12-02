//! Timing Shoal's own work. A daemon times each unit of work, such as a
//! request, tallying the steps it takes; with `SHOAL_PROFILE=1`, a process
//! also prints to stderr how long each of its daemon requests took. The
//! daemon's stderr is its log.
use std::{
    cell::RefCell,
    io::Write,
    sync::OnceLock,
    time::{Duration, Instant},
};

mod tally;

pub use tally::{Kind, SLOWEST, Source, Step, Tally};

/// Whether the process prints its timings, set once at startup.
static ENABLED: OnceLock<bool> = OnceLock::new();

/// Print timings from now on where `env` sets [`crate::env::PROFILE`] to
/// `1`. The first call decides.
pub fn enable(env: &crate::env::Environment) {
    let _ = ENABLED.set(
        env.var_os(crate::env::PROFILE)
            .is_some_and(|value| value == "1"),
    );
}

pub fn enabled() -> bool {
    ENABLED.get().copied().unwrap_or(false)
}

/// Prints a `kind` timing line for `subject` when dropped.
pub struct Span {
    kind: &'static str,
    subject: String,
    started: Instant,
}

tokio::task_local! {
    /// The unit of work the task does, if any.
    static UNIT: Unit;
}

struct Unit {
    /// The `kind subject` of its span, which the spans opened within it
    /// name.
    within: Option<String>,
    tally: RefCell<Tally>,
}

/// A span for `subject`, or none when not profiling. Within the work of
/// another span, its subject names that span.
pub fn span(kind: &'static str, subject: impl FnOnce() -> String) -> Option<Span> {
    enabled().then(|| {
        let outer = UNIT.try_with(|unit| unit.within.clone()).ok().flatten();
        let subject = match outer {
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

/// Do `work` as a unit of work, the work of `span`, and return the tally
/// of the steps it took on this task. The spans it opens name `span`. A
/// task it spawns works for no unit.
pub async fn within<F: Future>(span: &Option<Span>, work: F) -> (F::Output, Tally) {
    let unit = Unit {
        within: (span.as_ref()).map(|span| format!("{} {}", span.kind, span.subject)),
        tally: RefCell::default(),
    };
    let tallied = async {
        let output = work.await;
        (output, UNIT.with(|unit| unit.tally.take()))
    };
    UNIT.scope(unit, tallied).await
}

/// Count a step of `kind` that took `elapsed` in the unit this task works
/// for, if any. `source` runs only when the unit keeps the step.
pub fn step(kind: Kind, elapsed: Duration, source: impl FnOnce() -> Source) {
    let _ = UNIT.try_with(|unit| unit.tally.borrow_mut().add(kind, elapsed, source));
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

#[cfg(test)]
mod tests;
