//! A guard on the tests' waits for the gate, which ends the test process
//! with the gate's progress once a wait outlasts its limit, so a stalled run
//! names the step it stalled in.
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
    time::Duration,
};

use rustix::process::{Pid, Signal, kill_process_group};

use crate::{Gate, shoal_dirs, stand_in::StandInRequests, test_support::stalls};

/// A gate run takes a second or two; one far past this has stalled.
const HANG_LIMIT: Duration = Duration::from_secs(60);

/// Watches a wait until dropped. It runs on a thread of its own: a gate run
/// that blocks the runtime's threads, as starting an agent does until it
/// execs, would stop a guard on them as well.
pub(super) struct Watchdog {
    _done: mpsc::Sender<()>,
}

impl Watchdog {
    pub(super) fn start(awaited: String, progress: Progress) -> Self {
        let (done, dropped) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            let guard = stalls::HangGuard::start(HANG_LIMIT);
            while let Err(mpsc::RecvTimeoutError::Timeout) = dropped.recv_timeout(guard.remaining())
            {
                if guard.expired() {
                    let processes = child_processes();
                    let described = progress.describe(&processes);
                    eprintln!("no {awaited} within {HANG_LIMIT:?}; {described}");
                    progress.stop(&processes);
                    std::process::exit(1);
                }
            }
        });
        Self { _done: done }
    }
}

pub(super) struct Progress {
    pub(super) requests: Arc<StandInRequests>,
    pub(super) gate: Arc<Gate>,
    /// Where the gate keeps its runs' files.
    pub(super) runs: PathBuf,
    /// Where the fake agent counts its starts and ends.
    pub(super) agent: PathBuf,
}

impl Progress {
    fn describe(&self, processes: &Processes) -> String {
        let requests = (self.requests.all().into_iter())
            .map(|request| format!("{} {:?} {:?}", request.key, request.status, request.gate));
        let steps = self.gate.runs.steps();
        let entries = std::fs::read_dir(&self.runs)
            .into_iter()
            .flatten()
            .flatten();
        let runs = (entries.filter(|entry| entry.path().is_dir())).map(|entry| {
            let step = match steps.get(&entry.path()) {
                Some(step) => format!("{step:?}"),
                None => "ended, its files not removed".to_owned(),
            };
            format!("{}: {step}", entry.file_name().to_string_lossy())
        });
        let lines = |name| {
            let path = self.agent.join(name);
            std::fs::read_to_string(path).map_or(0, |lines| lines.lines().count())
        };
        format!(
            "requests: [{}]; gate runs: [{}]; the agent started {} and ended {} times; \
             processes: [{}]",
            requests.collect::<Vec<_>>().join(", "),
            runs.collect::<Vec<_>>().join(", "),
            lines("runs"),
            lines("ended"),
            match processes {
                Ok(rows) => (rows.iter().map(|row| row.join(" ")))
                    .collect::<Vec<_>>()
                    .join("; "),
                Err(error) => error.to_string(),
            },
        )
    }

    /// Does what the exit skips: the gate's guard would kill each agent's
    /// group, and the fixture would remove the agent's directory with its
    /// `hold` file.
    fn stop(&self, processes: &Processes) {
        let own = std::process::id().to_string();
        let rows = processes.iter().flatten();
        let leaders = rows.filter(|row| row[1] == own && row[0] == row[2]);
        for group in leaders.filter_map(|row| row[2].parse().ok()) {
            if let Some(group) = Pid::from_raw(group) {
                let _ = kill_process_group(group, Signal::KILL);
            }
        }
        let _ = shoal_dirs::remove_dir_opening(&self.agent);
    }
}

/// Each listed process's ID, parent, group, state and command.
type Processes = Result<Vec<Vec<String>>, &'static str>;

/// This test process's children, such as an agent that has not started its
/// program yet, and the members of the process groups they lead, as `ps`
/// lists them.
fn child_processes() -> Processes {
    let ps = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,ppid=,pgid=,stat=,comm="])
        .stdout(std::process::Stdio::piped())
        .spawn();
    let ps = ps.map_err(|_| "ps could not run")?;
    let ps_pid = ps.id().to_string();
    let listed = ps
        .wait_with_output()
        .map_err(|_| "ps could not list them")?;
    let listed = String::from_utf8_lossy(&listed.stdout);
    let rows: Vec<Vec<String>> = (listed.lines())
        .map(|line| {
            line.split_whitespace()
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        })
        .filter(|row| row.len() >= 5 && row[0] != ps_pid)
        .collect();
    let own = std::process::id().to_string();
    let children = (rows.iter())
        .filter(|row| row[1] == own)
        .map(|row| row[0].clone());
    let leaders: std::collections::HashSet<String> = children.collect();
    Ok(rows
        .into_iter()
        .filter(|row| row[1] == own || leaders.contains(&row[2]))
        .collect())
}
