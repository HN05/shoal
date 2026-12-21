mod query;
mod sequence;
mod writer;

use std::{
    fs::File,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use rustix::fs::{Mode, OFlags};
use shoal_protocol::program_status::{ProgramState, ProgramStatus, StatusSource};
use writer::{Writer, Written};

/// Only a terminal that answers neither request keeps the query waiting.
const QUERY_LIMIT: Duration = Duration::from_secs(3);

/// Shared by the link that receives the daemon's reports and the
/// supervisor that sees the agent exit.
#[derive(Clone, Default)]
pub(super) struct Reporter(Arc<Mutex<Reporting>>);

#[derive(Default)]
struct Reporting {
    writer: Option<Writer>,
    last: Option<ProgramStatus>,
}

impl Reporter {
    /// Asks before a child starts on the terminal.
    pub(super) fn query(&self) -> bool {
        let terminal =
            controlling_terminal().filter(|terminal| query::reads_protocol(terminal, QUERY_LIMIT));
        let writer = terminal.map(Writer::start);
        let reads = writer.is_some();
        self.lock().writer = writer;
        reads
    }

    pub(super) fn reports(&self) -> bool {
        self.lock().writer.is_some()
    }

    /// Queues the report without waiting for the terminal.
    pub(super) fn report(&self, status: ProgramStatus) {
        self.lock().record(status);
    }

    /// Waits a while for the terminal to take it.
    pub(super) async fn agent_exited(&self, code: i32) {
        let written = {
            let mut reporting = self.lock();
            let end = (reporting.last.as_ref()).and_then(|last| exit_report(last, code));
            end.and_then(|end| reporting.record(end))
        };
        if let Some(written) = written {
            written.wait().await;
        }
    }

    fn lock(&self) -> MutexGuard<'_, Reporting> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Reporting {
    fn record(&mut self, status: ProgramStatus) -> Option<Written> {
        let written =
            (self.writer.as_ref()).map(|writer| writer.queue(sequence::sequence(&status)));
        self.last = Some(status);
        written
    }
}

/// The agent's failure, or nothing in place of the turn its hooks reported,
/// which ended with it. What Shoal reported of its own records stays.
fn exit_report(last: &ProgramStatus, code: i32) -> Option<ProgramStatus> {
    let report = |state, message| ProgramStatus {
        state,
        title: last.title.clone(),
        message,
        source: StatusSource::ShoalRecords,
    };
    if code != 0 {
        return Some(report(ProgramState::Error, Some(exit_message(code))));
    }
    (last.source == StatusSource::AgentHooksTurn).then(|| report(ProgramState::Clear, None))
}

/// Names a signal past 128.
fn exit_message(code: i32) -> String {
    match code - 128 {
        signal if signal > 0 => format!("The agent ended on signal {signal}"),
        _ => format!("The agent exited with code {code}"),
    }
}

pub(super) fn controlling_terminal() -> Option<File> {
    let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC;
    let terminal = rustix::fs::open("/dev/tty", flags, Mode::empty()).ok()?;
    Some(File::from(terminal))
}

#[cfg(test)]
mod tests;
