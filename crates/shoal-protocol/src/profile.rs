use std::{
    cell::RefCell,
    io::Write,
    sync::OnceLock,
    time::{Duration, Instant},
};

mod activity;
mod tally;
mod waits;

pub use activity::{Activity, ActsFor};
pub use tally::{Kind, SLOWEST, Source, Step, Tally};
pub use waits::{UnitWaits, Waiting, current_wait, waits_for};

static ENABLED: OnceLock<bool> = OnceLock::new();

pub fn enable(env: &crate::env::Environment) {
    let _ = ENABLED.set(
        env.var_os(crate::env::PROFILE)
            .is_some_and(|value| value == "1"),
    );
}

pub fn enabled() -> bool {
    ENABLED.get().copied().unwrap_or(false)
}

pub struct Span {
    kind: &'static str,
    subject: String,
    started: Instant,
}

tokio::task_local! {
    static UNIT: Unit;
}

struct Unit {
    activity: Option<Activity>,
    within: Option<String>,
    tally: RefCell<Tally>,
}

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

#[cfg(any(test, feature = "test-support"))]
pub async fn within<F: Future>(span: &Option<Span>, work: F) -> (F::Output, Tally) {
    Tally::default().within(span, None, work).await
}

impl Tally {
    /// Only steps on this task contribute. Spawned tasks inherit no tally.
    pub async fn within<F: Future>(
        self,
        span: &Option<Span>,
        activity: Option<Activity>,
        work: F,
    ) -> (F::Output, Self) {
        let unit = Unit {
            activity,
            within: (span.as_ref()).map(|span| format!("{} {}", span.kind, span.subject)),
            tally: RefCell::new(self),
        };
        let tallied = async {
            let output = work.await;
            (output, UNIT.with(|unit| unit.tally.take()))
        };
        UNIT.scope(unit, tallied).await
    }
}

pub fn step(kind: Kind, elapsed: Duration, source: impl FnOnce() -> Source) {
    let _ = UNIT.try_with(|unit| unit.tally.borrow_mut().add(kind, elapsed, source));
}

impl Drop for Span {
    fn drop(&mut self) {
        line(self.kind, self.started.elapsed(), &self.subject);
    }
}

pub fn line(kind: &str, elapsed: Duration, subject: &str) {
    let millis = elapsed.as_secs_f64() * 1000.0;
    // One write per line keeps concurrent tasks from interleaving within it.
    let text = format!("profile {kind} {millis:.1}ms {subject}\n");
    let _ = std::io::stderr().lock().write_all(text.as_bytes());
}

#[cfg(test)]
mod tests;
