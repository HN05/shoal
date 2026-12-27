//! The wrapper reads the tree every [`INTERVAL`], since a sample every ten
//! seconds would miss the peak. On Linux the control group the command shares
//! with the wrapper counts its OOM kills.
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use rustix::process::Signal;
use shoal_core::{
    build_tools::MemoryOutside,
    process::{
        control_group::{self, CpuTime},
        oom,
        usage::{TreeUsage, tree_usage},
    },
};
use shoal_protocol::protocol::ScopeMemory;
use tokio::{sync::watch, time::Instant};

use super::admission::{PauseRequest, Pausing};
use super::curve_reads::{CurveReads, Measured};
use super::pause_progress::{Progress, Settled};

/// The second sender takes what of that the reads cannot show in RAM.
pub(super) type Usage = (watch::Sender<u64>, watch::Sender<u64>);

const INTERVAL: Duration = Duration::from_secs(1);

/// macOS compresses and swaps a stopped process's pages only as other work
/// needs the memory.
const SETTLES_WITHIN: Duration = Duration::from_secs(10);

/// On macOS the compressor and swap take a stopped process's idle pages. On
/// Linux only a scope's reclaim pushes them out, so a tree there stops instead.
pub(super) const FREEZES: bool = cfg!(target_os = "macos");

pub(super) struct Watch {
    read: Arc<Mutex<Read>>,
    /// The control group, with its count of OOM kills when the command started.
    kills: Option<(PathBuf, u64)>,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Default)]
struct Read {
    peak: u64,
    curve: CurveReads,
    /// A pause frees it.
    resident: u64,
    /// Compressed or in swap.
    swapped: u64,
    /// Such as booted simulators, which a pause leaves in RAM.
    outside: u64,
    paused: bool,
    /// Tells a settling pause whether it still stands.
    pause: u64,
    /// None once the pause settled.
    progress: Option<Progress>,
}

/// A watch dropped unfinished, as when its command's registration fails,
/// reads no more.
impl Drop for Watch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(super) struct Pauses {
    pub(super) pausing: Pausing,
    pub(super) freezes: bool,
}

impl Watch {
    /// A tree's sum counts a shared page once per process, and on macOS pages
    /// out of RAM too, so `unproven` says none of it is shown in RAM.
    pub(super) fn start(
        pid: u32,
        using: Usage,
        (curve, outside): (CurveReads, Outside),
        pauses: Pauses,
    ) -> Self {
        let group = oom::group_of(pid).ok().flatten();
        Self::start_in(pid, group, using, (curve, outside), Some(pauses))
    }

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

    /// Others share that group, so a kill of one of them counts too, which
    /// makes the next estimate err high.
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

/// A tree's sum does not tell user mode apart. Only machines whose kernel
/// counts what it evicts read that, and those run commands in scopes.
fn in_all(total: Duration) -> CpuTime {
    CpuTime { total, user: None }
}

impl Read {
    /// A running tree shows none of it in RAM. A paused one holds what its
    /// pages left in RAM, the rest is out of it, and its curve holds no reading
    /// while it is paused.
    fn add(&mut self, at: Duration, usage: TreeUsage, outside: u64) -> (u64, u64) {
        self.resident = usage.resident;
        self.swapped = usage.memory.saturating_sub(usage.resident);
        self.outside = outside;
        let memory = usage.memory.saturating_add(outside);
        if self.paused {
            if let Some(progress) = &mut self.progress {
                progress.read(usage.resident);
            }
            self.curve.skip(at, Some(in_all(usage.cpu)));
            return self.paused_hold(&usage);
        }
        self.peak = self.peak.max(memory);
        (self.curve).read(at, memory, Some(in_all(usage.cpu)), usage.programs);
        (memory, memory)
    }

    /// A tree that does not freeze, one that only stops, or one whose group
    /// takes no signal, stops instead.
    fn pause(&mut self, pid: u32, asked: Option<PauseRequest>, pauses: &Pauses) -> Option<Settle> {
        self.pause += 1;
        let Some(asked) = asked else {
            if self.paused {
                let _ = signal_group(pid, Signal::CONT);
            }
            self.paused = false;
            if let Some(freed) = self.progress.take().and_then(Progress::cut_short) {
                pauses.pausing.cut_short(freed);
            }
            return None;
        };
        let stops = !pauses.freezes || pauses.pausing.stops();
        if stops || signal_group(pid, Signal::STOP).is_none() {
            pauses.pausing.stop_instead(asked, None);
            return None;
        }
        self.paused = true;
        let progress = Progress::begin(self.resident, self.swapped);
        self.progress = Some(progress);
        Some(Settle {
            pid,
            held: self.resident,
            progress,
            pause: self.pause,
            asked,
        })
    }

    fn stands(&self, pause: u64) -> bool {
        self.paused && self.pause == pause
    }

    fn paused_hold(&self, usage: &TreeUsage) -> (u64, u64) {
        let held = usage.resident.saturating_add(self.outside);
        (held, usage.memory.saturating_sub(usage.resident))
    }
}

struct Settle {
    pid: u32,
    held: u64,
    progress: Progress,
    /// A later pause or thaw outdates it.
    pause: u64,
    asked: PauseRequest,
}

impl Settle {
    /// A pause that freed too little has the holder continue the tree and stop
    /// its command instead. One that a thaw or a later pause outdated reports
    /// nothing.
    async fn run(self, reading: Arc<Mutex<Read>>, pausing: Pausing) {
        let pid = self.pid;
        let mut interval = tokio::time::interval(INTERVAL);
        let deadline = Instant::now() + SETTLES_WITHIN;
        let mut left: Option<(Settled, TreeUsage)> = None;
        while Instant::now() < deadline {
            interval.tick().await;
            if let Ok(Ok(usage)) = tokio::task::spawn_blocking(move || tree_usage(pid)).await {
                let ram = self.progress.freed(usage.resident);
                left = Some((Settled::of(self.held, usage.resident, ram), usage));
            }
            if left.as_ref().is_some_and(|(freed, _)| freed.is_enough()) {
                break;
            }
        }
        let mut read = reading.lock().expect("tree reads do not panic");
        if !read.stands(self.pause) {
            return;
        }
        read.progress = None;
        match left {
            Some((freed, usage)) if freed.is_enough() => {
                pausing.reclaimed(freed, read.paused_hold(&usage), self.asked.pause);
            }
            Some((freed, _)) => pausing.stop_instead(self.asked, Some(freed)),
            None => pausing.stop_instead(self.asked, None),
        }
    }
}

fn signal_group(pid: u32, signal: Signal) -> Option<()> {
    let group = rustix::process::Pid::from_raw(i32::try_from(pid).ok()?)?;
    rustix::process::kill_process_group(group, signal).ok()
}

/// Never without `pauses`.
async fn pause_asked(pauses: &mut Option<Pauses>) -> Option<PauseRequest> {
    match pauses {
        Some(pauses) => pauses.pausing.changed().await,
        None => std::future::pending().await,
    }
}

/// What the build tools cause outside the tree counts as the run's own.
pub(super) type Outside = Vec<Box<dyn MemoryOutside>>;

/// A reader that fails counts nothing at that read.
fn read_outside(outside: &mut Outside) -> u64 {
    (outside.iter_mut())
        .filter_map(|outside| outside.read().ok())
        .sum()
}

fn oom_kills(group: &Path) -> Option<u64> {
    control_group::oom_kills(group).ok().flatten()
}

#[cfg(test)]
mod tests;
