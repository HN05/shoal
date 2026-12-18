//! What a command that runs in no scope of its own, as on macOS, holds, uses
//! and runs, and the pauses higher-ranked work asks of it: the wrapper reads
//! its process tree every [`INTERVAL`], summing what each process holds and
//! used as the daemon's usage samples do, and keeps the peak, which a sample
//! every ten seconds would miss, and the curve. On Linux the control group
//! it shares with the wrapper counts its OOM kills.
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use rustix::process::Signal;
use shoal_core::{
    build_tools::MemoryOutside,
    process::{
        control_group, oom,
        usage::{TreeUsage, tree_usage},
    },
};
use shoal_protocol::protocol::ScopeMemory;
use tokio::{sync::watch, time::Instant};

use super::admission::{Freed, PauseRequest, Pausing};
use super::curve_reads::{CurveReads, Measured};

/// Where a tree's reads report what it holds, and what of that they cannot
/// show in RAM.
pub(super) type Usage = (watch::Sender<u64>, watch::Sender<u64>);

/// How often the command's tree is read.
const INTERVAL: Duration = Duration::from_secs(1);

/// How long a frozen tree's pages have to leave RAM before its pause counts
/// as freeing too little. macOS compresses and swaps a stopped process's
/// pages only as other work needs the memory.
const SETTLES_WITHIN: Duration = Duration::from_secs(10);

/// Whether a frozen tree frees memory here. On macOS the compressor and
/// swap take a stopped process's idle pages. On Linux only a scope's
/// reclaim pushes them out, so a tree there stops instead.
pub(super) const FREEZES: bool = cfg!(target_os = "macos");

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
    /// What the tree held in RAM at the latest read, which a pause frees.
    resident: u64,
    /// What the run's build tools held outside its tree at the latest read,
    /// such as booted simulators, which a pause leaves in RAM.
    outside: u64,
    /// Whether the tree's group is stopped for higher-ranked work.
    paused: bool,
    /// How many pauses and thaws the tree has taken, which tells a settling
    /// pause whether it still stands.
    pause: u64,
}

/// A watch dropped unfinished, as when its command's registration fails,
/// reads no more.
impl Drop for Watch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// How a tree takes the pauses higher-ranked work asks of it.
pub(super) struct Pauses {
    pub(super) pausing: Pausing,
    /// Whether its group freezes, as [`FREEZES`] says, rather than stops.
    pub(super) freezes: bool,
}

impl Watch {
    /// Read the tree of the command `pid`, with what its build tools cause
    /// `outside` it, telling `using` what it holds after each read, and
    /// `unproven` that none of it is shown in RAM: a tree's sum counts a
    /// shared page once per process, and on macOS pages out of RAM too. It
    /// takes `pauses` as their [`Pauses::freezes`] says.
    pub(super) fn start(
        pid: u32,
        using: Usage,
        (curve, outside): (CurveReads, Outside),
        pauses: Pauses,
    ) -> Self {
        let group = oom::group_of(pid).ok().flatten();
        Self::start_in(pid, group, using, (curve, outside), Some(pauses))
    }

    /// [`Self::start`] for the command `pid` in the control group `group`.
    fn start_in(
        pid: u32,
        group: Option<PathBuf>,
        (using, unproven): Usage,
        (curve, outside): (CurveReads, Outside),
        mut pauses: Option<Pauses>,
    ) -> Self {
        let kills = group.and_then(|group| {
            let before = oom_kills(&group)?;
            Some((group, before))
        });
        let read = Arc::new(Mutex::new(Read {
            curve,
            ..Read::default()
        }));
        let reading = read.clone();
        let outside = Arc::new(Mutex::new(outside));
        let task = tokio::spawn(async move {
            let started = Instant::now();
            let mut interval = tokio::time::interval(INTERVAL);
            loop {
                let asked = tokio::select! {
                    _ = interval.tick() => None,
                    asked = pause_asked(&mut pauses) => Some(asked),
                };
                if let (Some(asked), Some(pauses)) = (asked, &pauses) {
                    let mut read = reading.lock().expect("tree reads do not panic");
                    let was_paused = read.paused;
                    if let Some(settle) = read.pause(pid, asked, pauses) {
                        tokio::spawn(settle.run(reading.clone(), pauses.pausing.clone()));
                    }
                    if was_paused && !read.paused {
                        read.curve.skip(started.elapsed(), None);
                    }
                    continue;
                }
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
                let mut read = reading.lock().expect("tree reads do not panic");
                let (held, unread) = read.add(started.elapsed(), usage, outside);
                unproven.send_replace(unread);
                using.send_replace(held);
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

impl Read {
    /// Add the read `at` after the command started, which found `usage` in
    /// its tree and `outside` it, returning what the command holds and what
    /// of that no reading shows in RAM. A running tree shows none of it in
    /// RAM. A paused one holds what its pages left in RAM, the rest is out
    /// of it, and its curve holds no reading while it is paused.
    fn add(&mut self, at: Duration, usage: TreeUsage, outside: u64) -> (u64, u64) {
        self.resident = usage.resident;
        self.outside = outside;
        let memory = usage.memory.saturating_add(outside);
        if self.paused {
            self.curve.skip(at, Some(usage.cpu));
            return self.paused_hold(&usage);
        }
        self.peak = self.peak.max(memory);
        (self.curve).read(at, memory, Some(usage.cpu), usage.programs);
        (memory, memory)
    }

    /// Stop the group of the command `pid` for the pause `asked` for,
    /// returning the wait for its pages to leave RAM, or continue it
    /// without one. A tree that does not freeze, one that only stops, or
    /// one whose group takes no signal, stops instead.
    fn pause(&mut self, pid: u32, asked: Option<PauseRequest>, pauses: &Pauses) -> Option<Settle> {
        self.pause += 1;
        let Some(asked) = asked else {
            if self.paused {
                let _ = signal_group(pid, Signal::CONT);
            }
            self.paused = false;
            return None;
        };
        let stops = !pauses.freezes || pauses.pausing.stops();
        if stops || signal_group(pid, Signal::STOP).is_none() {
            pauses.pausing.stop_instead(asked, None);
            return None;
        }
        self.paused = true;
        Some(Settle {
            pid,
            held: self.resident,
            pause: self.pause,
            asked,
        })
    }

    /// Whether the pause `pause` still stands.
    fn stands(&self, pause: u64) -> bool {
        self.paused && self.pause == pause
    }

    /// What the paused run holds in RAM, the tree's resident pages and all
    /// it holds outside the tree, and what of its tree left RAM.
    fn paused_hold(&self, usage: &TreeUsage) -> (u64, u64) {
        let held = usage.resident.saturating_add(self.outside);
        (held, usage.memory.saturating_sub(usage.resident))
    }
}

/// The wait for a stopped tree's pages to leave RAM.
struct Settle {
    pid: u32,
    /// What the tree held in RAM as it stopped.
    held: u64,
    /// The pause it serves, which a later pause or thaw outdates.
    pause: u64,
    asked: PauseRequest,
}

impl Settle {
    /// Read the stopped tree until half of what it held left RAM, or for
    /// [`SETTLES_WITHIN`], then report what the pause freed. A pause that
    /// freed too little has the holder continue the tree and stop its
    /// command instead. One that a thaw or a later pause outdated reports
    /// nothing.
    async fn run(self, reading: Arc<Mutex<Read>>, pausing: Pausing) {
        let pid = self.pid;
        let mut interval = tokio::time::interval(INTERVAL);
        let deadline = Instant::now() + SETTLES_WITHIN;
        let mut left = None;
        while Instant::now() < deadline {
            interval.tick().await;
            if let Ok(Ok(usage)) = tokio::task::spawn_blocking(move || tree_usage(pid)).await {
                left = Some(usage);
            }
            let settled = left
                .as_ref()
                .is_some_and(|usage| self.freed(usage).is_enough());
            if settled {
                break;
            }
        }
        let read = reading.lock().expect("tree reads do not panic");
        if !read.stands(self.pause) {
            return;
        }
        match left {
            Some(usage) if self.freed(&usage).is_enough() => {
                let freed = self.freed(&usage);
                pausing.reclaimed(freed, read.paused_hold(&usage), self.asked.pause);
            }
            Some(usage) => {
                let freed = self.freed(&usage);
                pausing.stop_instead(self.asked, Some(freed));
            }
            None => pausing.stop_instead(self.asked, None),
        }
    }

    /// What the pause freed by the time `usage` was read.
    fn freed(&self, usage: &TreeUsage) -> Freed {
        Freed::of(self.held, usage.resident)
    }
}

/// Send `signal` to the process group the command `pid` leads, none where
/// that fails.
fn signal_group(pid: u32, signal: Signal) -> Option<()> {
    let group = rustix::process::Pid::from_raw(i32::try_from(pid).ok()?)?;
    rustix::process::kill_process_group(group, signal).ok()
}

/// Resolves once `pauses` asks the command to pause, with the pause, or to
/// resume, without one; never without `pauses`.
async fn pause_asked(pauses: &mut Option<Pauses>) -> Option<PauseRequest> {
    match pauses {
        Some(pauses) => pauses.pausing.changed().await,
        None => std::future::pending().await,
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
