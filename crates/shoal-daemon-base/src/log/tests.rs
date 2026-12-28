use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
};

use rustix::io::Errno;
use shoal_core::config::daemon_log::{DaemonLog, LogLevel};

use super::{Levels, SLOW, subscriber::subscriber};
use crate::slow_record::{SlowRecord, Unit, waits_for};
use shoal_protocol::{running_units::UnitName, slow_units::UnitKind};

/// What a subscriber wrote, shared with the writers it makes.
#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<u8>>>);

impl Write for Written {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Written {
    /// Each line without its local date and time.
    fn lines(&self) -> Vec<String> {
        let text = String::from_utf8(self.0.lock().unwrap().clone()).unwrap();
        (text.lines())
            .map(|line| line.splitn(3, ' ').nth(2).unwrap_or(line).to_owned())
            .collect()
    }
}

struct Full;

impl Write for Full {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(Errno::NOSPC.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Run `log` under a subscriber at `levels`, returning the lines it wrote.
fn logged(levels: DaemonLog, log: impl FnOnce(&Levels)) -> Vec<String> {
    let written = Written::default();
    let out = written.clone();
    let (subscriber, levels) = subscriber(levels, move || out.clone());
    tracing::subscriber::with_default(subscriber, || log(&levels));
    written.lines()
}

#[test]
fn a_line_has_the_time_level_message_and_fields() {
    let lines = logged(DaemonLog::default(), |_| {
        crate::log!("auto cleanup: {}", "failed");
        tracing::warn!(space = 3, "agent stopped");
    });
    assert_eq!(
        lines,
        ["INFO auto cleanup: failed", "WARN agent stopped space=3"]
    );
}

#[test]
fn a_line_starts_with_the_local_date_and_time() {
    let written = Written::default();
    let out = written.clone();
    let (subscriber, _) = subscriber(DaemonLog::default(), move || out.clone());
    tracing::subscriber::with_default(subscriber, || crate::log!("started"));
    let text = String::from_utf8(written.0.lock().unwrap().clone()).unwrap();
    let lengths: Vec<usize> = text.splitn(3, ' ').take(2).map(str::len).collect();
    assert_eq!(lengths, [10, 8], "{text}");
}

#[test]
fn a_library_event_names_its_target() {
    let lines = logged(DaemonLog::default(), |_| {
        tracing::warn!(target: "hyper_util::client", "connection reset");
        let record = tracing_log::log::Record::builder()
            .level(tracing_log::log::Level::Error)
            .target("reqwest::connect")
            .args(format_args!("handshake failed"))
            .build();
        tracing_log::format_trace(&record).unwrap();
    });
    assert_eq!(
        lines,
        [
            "WARN hyper_util::client: connection reset",
            "ERROR reqwest::connect: handshake failed",
        ]
    );
}

#[test]
fn shoal_and_its_libraries_log_at_their_own_levels() {
    let levels = DaemonLog {
        level: LogLevel::Debug,
        dependencies: LogLevel::Error,
    };
    let lines = logged(levels, |_| {
        tracing::debug!("own detail");
        tracing::trace!("own trace");
        tracing::warn!(target: "h2::codec", "library warning");
        tracing::error!(target: "h2::codec", "library error");
    });
    assert_eq!(
        lines,
        ["DEBUG own detail", "ERROR h2::codec: library error"]
    );
}

#[test]
fn setting_levels_changes_what_later_events_log() {
    let lines = logged(DaemonLog::default(), |levels| {
        tracing::debug!("before");
        levels.set(DaemonLog {
            level: LogLevel::Debug,
            dependencies: LogLevel::Off,
        });
        tracing::debug!("after");
        tracing::error!(target: "h2::codec", "library error");
    });
    assert_eq!(lines, ["DEBUG after"]);
}

#[test]
fn a_line_it_cannot_write_is_dropped() {
    let (subscriber, _) = subscriber(DaemonLog::default(), || Full);
    tracing::subscriber::with_default(subscriber, || crate::log!("disk full"));
}

#[tokio::test(start_paused = true)]
async fn long_work_that_waits_logs_what_holds_it_up() {
    let written = Written::default();
    let out = written.clone();
    let (subscriber, _) = subscriber(DaemonLog::default(), move || out.clone());
    let _logs = tracing::subscriber::set_default(subscriber);
    let removal = UnitName {
        kind: UnitKind::Pass,
        subject: "removal".into(),
    };
    let waits = async {
        let _waiting = waits_for("agent_handover", move || vec![removal.clone()]);
        tokio::time::sleep(SLOW * 2).await;
    };

    let record = SlowRecord::default();
    let cleanup = super::when_slow("pass cleanup", waits);
    (record.timed(Unit::pass("cleanup"), &None, cleanup)).await;

    let lines = written.lines();
    let running = "INFO pass cleanup still running after 1m 0s, \
                   waiting for agent_handover, held by pass removal";
    assert!(lines.iter().any(|line| line == running), "{lines:?}");
}

#[test]
fn durations_show_their_two_largest_units() {
    use std::time::Duration;
    assert_eq!(super::elapsed(Duration::from_secs(45)), "45s");
    assert_eq!(super::elapsed(Duration::from_secs(125)), "2m 5s");
    assert_eq!(super::elapsed(Duration::from_secs(7_380)), "2h 3m");
}

#[tokio::test(start_paused = true)]
async fn the_log_names_both_sides_of_a_long_gate_wait() {
    let gates = crate::gates::Gates::default();
    let record = crate::slow_record::SlowRecord::default();
    let repo = "repo".into();
    let _held = record.pass("cleanup", gates.lock_git(&repo)).await;
    let waiting = record.pass("checkout sync", gates.lock_git(&repo));
    tokio::pin!(waiting);
    assert!(futures_util::poll!(&mut waiting).is_pending());
    tokio::time::advance(std::time::Duration::from_secs(61)).await;
    let lines = logged(DaemonLog::default(), |_| {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(waiting.as_mut().poll(&mut context).is_pending());
    });
    assert_eq!(
        lines,
        ["INFO pass checkout sync waiting 1m 1s for git held by pass cleanup for 1m 1s"]
    );
}
