//! What a command that runs in no scope of its own, as on macOS, holds, uses
//! and runs: the wrapper reads its process tree every [`INTERVAL`], summing
//! what each process holds and used as the daemon's usage samples do, and
//! keeps the peak, which a sample every ten seconds would miss, and the
//! curve. On Linux the control group it shares with the wrapper counts its
//! OOM kills.
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use shoal_core::{
    build_tools::MemoryOutside,
    process::{control_group, oom, usage::tree_usage},
};
use shoal_protocol::protocol::ScopeMemory;
use tokio::{sync::watch, time::Instant};

use super::curve_reads::{CurveReads, Measured};
use super::jobs::Concurrent;

/// Where a tree's reads report what it holds, and what of that they cannot
/// show in RAM.
pub(super) type Usage = (watch::Sender<u64>, watch::Sender<u64>);

/// How often the command's tree is read.
const INTERVAL: Duration = Duration::from_secs(1);

/// A running command's tree, read in the background.
pub(super) struct Watch {
    read: Arc<Mutex<Read>>,
    /// The control group the command runs in, with its count of OOM kills
    /// when the command started; none where it cannot be read.
    kills: Option<(PathBuf, u64)>,
    task: tokio::task::JoinHandle<()>,
}

/// What the tree's reads found.
#[derive(Default)]
struct Read {
    peak: u64,
    curve: CurveReads,
}

/// A watch dropped unfinished, as when its command's registration fails,
/// reads no more.
impl Drop for Watch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Watch {
    /// Read the tree of the command `pid`, with what its build tools cause
    /// `outside` it, telling `using` what it holds after each read, and
    /// `unproven` that none of it is shown in RAM: a tree's sum counts a
    /// shared page once per process, and on macOS pages out of RAM too.
    pub(super) fn start(
        pid: u32,
        using: Usage,
        (concurrent, outside): (Concurrent, Outside),
    ) -> Self {
        let group = oom::group_of(pid).ok().flatten();
        Self::start_in(pid, group, using, (concurrent, outside))
    }

    /// [`Self::start`] for the command `pid` in the control group `group`.
    fn start_in(
        pid: u32,
        group: Option<PathBuf>,
        (using, unproven): Usage,
        (concurrent, outside): (Concurrent, Outside),
    ) -> Self {
        let kills = group.and_then(|group| {
            let before = oom_kills(&group)?;
            Some((group, before))
        });
        let read = Arc::new(Mutex::new(Read {
            peak: 0,
            curve: CurveReads::following(concurrent),
        }));
        let reading = read.clone();
        let outside = Arc::new(Mutex::new(outside));
        let task = tokio::spawn(async move {
            let started = Instant::now();
            let mut interval = tokio::time::interval(INTERVAL);
            loop {
                interval.tick().await;
                let outside = outside.clone();
                let usage = tokio::task::spawn_blocking(move || {
                    let usage = tree_usage(pid)?;
                    let outside =
                        read_outside(&mut outside.lock().expect("outside reads do not panic"));
                    anyhow::Ok((usage, outside))
                });
                let Ok(Ok((usage, outside))) = usage.await else {
                    continue;
                };
                let memory = usage.memory.saturating_add(outside);
                let mut read = reading.lock().expect("tree reads do not panic");
                read.peak = read.peak.max(memory);
                let at = started.elapsed();
                (read.curve).read(at, memory, Some(usage.cpu), usage.programs);
                unproven.send_replace(memory);
                using.send_replace(memory);
            }
        });
        Self { read, kills, task }
    }

    /// The most memory the command's tree held while it ran, its curve, and
    /// the OOM kills in its control group meanwhile. Others share that
    /// group, so a kill of one of them counts too, which makes the next
    /// estimate err high.
    pub(super) fn finish(self) -> Measured {
        self.task.abort();
        let oom_kills = (self.kills.as_ref())
            .and_then(|(group, before)| Some(oom_kills(group)?.saturating_sub(*before)));
        let read = self.read.lock().expect("tree reads do not panic");
        Measured {
            memory: Some(ScopeMemory {
                oom_kills: oom_kills.unwrap_or(0),
                peak: read.peak,
            }),
            curve: read.curve.curve(),
        }
    }
}

/// What a run's build tools cause outside its tree, which counts as the
/// run's own.
pub(super) type Outside = Vec<Box<dyn MemoryOutside>>;

/// A reader that fails counts nothing at that read.
fn read_outside(outside: &mut Outside) -> u64 {
    (outside.iter_mut())
        .filter_map(|outside| outside.read().ok())
        .sum()
}

/// How many processes of `group` any OOM killer killed, where it reads.
fn oom_kills(group: &Path) -> Option<u64> {
    control_group::oom_kills(group).ok().flatten()
}

#[cfg(test)]
mod tests;
