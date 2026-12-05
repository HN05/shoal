//! The daemon's subscriber, which writes the events of Shoal and of the
//! libraries it uses to stderr at the levels its config sets.
use anyhow::{Context, Result};
use shoal_core::config::daemon_log::{DaemonLog, LogLevel};
use tracing::level_filters::LevelFilter;
use tracing_log::AsLog;
use tracing_subscriber::{
    Registry, filter::Targets, fmt::MakeWriter, layer::SubscriberExt, reload,
    util::SubscriberInitExt,
};

use super::line::{Line, OWN_TARGETS};

/// The levels the installed subscriber writes, which a config reload
/// changes. Clones change the same subscriber.
#[derive(Clone)]
pub struct Levels(reload::Handle<Targets, Registry>);

/// Write the process's events to stderr from now on, at `levels`, with the
/// records of the `log` crate among them. A process installs it once, as it
/// starts.
pub fn install(levels: DaemonLog) -> Result<Levels> {
    let (subscriber, handle) = subscriber(levels, std::io::stderr);
    subscriber
        .try_init()
        .context("install the daemon log's subscriber")?;
    set_log_crate_level(levels);
    Ok(handle)
}

/// [`install`] at the default levels, for a test whose daemon logs as a
/// running daemon does. The test's first call installs it.
#[cfg(any(test, feature = "test-support"))]
pub fn install_for_test() {
    let _ = install(DaemonLog::default());
}

impl Levels {
    /// Write the events at `levels` from now on.
    pub fn set(&self, levels: DaemonLog) {
        // Fails only once the subscriber is gone, which never happens to the
        // global one.
        let _ = self.0.reload(targets(levels));
        set_log_crate_level(levels);
    }
}

/// A subscriber that writes events at `levels` to `out`, and what changes
/// its levels.
pub(super) fn subscriber<W>(
    levels: DaemonLog,
    out: W,
) -> (impl tracing::Subscriber + Send + Sync + 'static, Levels)
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let (filter, handle) = reload::Layer::new(targets(levels));
    let lines = tracing_subscriber::fmt::layer()
        .event_format(Line)
        .with_writer(out)
        // Reporting a failed write would write to stderr again, and panic.
        .log_internal_errors(false);
    (Registry::default().with(filter).with(lines), Levels(handle))
}

/// Shoal's own events at `levels.level`, and every other at
/// `levels.dependencies`.
fn targets(levels: DaemonLog) -> Targets {
    Targets::new()
        .with_target(OWN_TARGETS, filter(levels.level))
        .with_default(filter(levels.dependencies))
}

/// Keep the `log` crate from building records no level writes.
fn set_log_crate_level(levels: DaemonLog) {
    let most = filter(levels.level).max(filter(levels.dependencies));
    tracing_log::log::set_max_level(most.as_log());
}

fn filter(level: LogLevel) -> LevelFilter {
    match level {
        LogLevel::Off => LevelFilter::OFF,
        LogLevel::Error => LevelFilter::ERROR,
        LogLevel::Warn => LevelFilter::WARN,
        LogLevel::Info => LevelFilter::INFO,
        LogLevel::Debug => LevelFilter::DEBUG,
        LogLevel::Trace => LevelFilter::TRACE,
    }
}
