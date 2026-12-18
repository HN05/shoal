//! What the scope a command runs in records of its memory, and the pauses
//! higher-ranked work asks of it. The scope goes with its last process, so a
//! kill whose scope is gone counts by the work slice's count instead.
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use rustix::process::Signal;
use shoal_core::process::{control_group, oom, programs::programs};
use shoal_protocol::protocol::ScopeMemory;
use tokio::{sync::watch, time::Instant};

use super::admission::{Freed, PauseRequest, Pausing};
use super::curve_reads::{CurveReads, Measured};

/// How often a running command's scope is read.
const INTERVAL: Duration = Duration::from_secs(1);

/// The exit code of a command the kernel killed, as SIGKILL ends it.
const KILLED: i32 = 128 + Signal::KILL.as_raw();

/// The slice's count of kills before a command starts, which a kill of the
/// command before its scope is found shows against.
pub(super) struct Baseline {
    slice_kills: Option<u64>,
}

impl Baseline {
    /// The slice's count of kills now, before the command starts.
    pub(super) fn read() -> Self {
        Self {
            slice_kills: slice_count(),
        }
    }

    /// Read the scope of the command `pid`, this process's child, which it
    /// moves into once its launcher has started it, telling `using` what
    /// the scope holds after each read, and pause it as `pausing` asks.
    pub(super) fn watch(
        self,
        pid: u32,
        using: Option<watch::Sender<u64>>,
        pausing: Option<Pausing>,
        curve: CurveReads,
    ) -> Watch {
        let read = Read {
            slice_kills: self.slice_kills,
            curve,
            ..Read::default()
        };
        Watch::start(pid, read, (using, pausing))
    }
}

/// A running command's scope, read in the background.
pub(super) struct Watch {
    read: Arc<Mutex<Read>>,
    /// When the reads began, from which the curve's steps count.
    started: Instant,
    task: tokio::task::JoinHandle<()>,
}

/// What the scope's reads found.
#[derive(Default)]
struct Read {
    /// The scope, once the command has moved into it.
    scope: Option<PathBuf>,
    memory: ScopeMemory,
    /// The scope's working set at the latest read, without what it
    /// swapped out while paused.
    held: u64,
    /// What the scope holds in swap, which a running scope's working set
    /// counts and a paused one's leaves out.
    swapped: u64,
    /// What of `held` is active page cache, which outlasts the command.
    cached: u64,
    /// Whether the scope is frozen for higher-ranked work.
    paused: bool,
    /// How many pauses and thaws the scope has taken, which tells a
    /// reclaim whether its pause still stands.
    pause: u64,
    /// The slice's count of kills at the latest read.
    slice_kills: Option<u64>,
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
    /// Read the scope of the command `pid` from `read`, the reads so far,
    /// telling `using` what it holds and pausing it as `pausing` asks.
    fn start(
        pid: u32,
        read: Read,
        (using, mut pausing): (Option<watch::Sender<u64>>, Option<Pausing>),
    ) -> Self {
        let read = Arc::new(Mutex::new(read));
        let reading = read.clone();
        let started = Instant::now();
        let task = tokio::spawn(async move {
            let mut interval = tokio::time::interval(INTERVAL);
            loop {
                let asked = tokio::select! {
                    _ = interval.tick() => None,
                    asked = paused(&mut pausing) => Some(asked),
                };
                let reclaim = (reading.lock().expect("scope reads do not panic")).step(
                    (pid, started.elapsed()),
                    asked,
                    (using.as_ref(), pausing.as_ref()),
                );
                // The reclaim runs apart, so a thaw that comes meanwhile, as
                // after a daemon restart, still takes effect.
                if let (Some(reclaim), Some(pausing)) = (reclaim, &pausing) {
                    tokio::spawn(reclaim.run(reading.clone(), pausing.clone()));
                }
            }
        });
        Self {
            read,
            started,
            task,
        }
    }

    /// What the scope recorded once the command ended with `code`: no
    /// memory where it never ran in a scope of its own and no kill shows.
    pub(super) fn finish(self, code: i32) -> Measured {
        self.task.abort();
        let mut read = self.read.lock().expect("scope reads do not panic");
        read.last(code, self.started.elapsed(), slice_count);
        Measured {
            memory: read.recorded(),
            curve: read.curve.curve(),
        }
    }
}

/// The reclaim that pushes a frozen scope's memory to swap.
struct Reclaim {
    scope: PathBuf,
    bytes: u64,
    /// The pause it serves, which a later pause or thaw outdates.
    pause: u64,
    /// The holder's pause it serves, which a reconnect outdates too, with
    /// why the scope froze, which its stop names should the reclaim fail.
    asked: PauseRequest,
}

impl Reclaim {
    /// Push the memory to swap, off the runtime since it takes as long as
    /// the writes. A reclaim that fails, or frees less than half of what
    /// the scope held, as locked pages or full swap leave it, frees too
    /// little, so the holder thaws the scope and stops its command instead.
    /// One that read the scope after it reports what it freed either way,
    /// which tells the daemon whether this machine's pauses free memory.
    /// A reclaim whose pause a thaw or a later pause outdated changes
    /// nothing, and the holder drops one a reconnect outdated.
    async fn run(self, reading: Arc<Mutex<Read>>, pausing: Pausing) {
        let (scope, bytes) = (self.scope, self.bytes);
        let reclaimed = tokio::task::spawn_blocking(move || {
            control_group::reclaim(&scope, bytes)?;
            let resident = control_group::resident(&scope)?;
            let swapped = control_group::swapped(&scope)?;
            anyhow::Ok(resident.map(|resident| (resident, swapped.unwrap_or(0))))
        });
        let left = match reclaimed.await {
            Ok(Ok(Some(left))) => Some(left),
            _ => None,
        };
        let read = reading.lock().expect("scope reads do not panic");
        if !(read.paused && read.pause == self.pause) {
            return;
        }
        match left {
            Some((resident, swapped)) if Freed::of(bytes, resident).is_enough() => {
                let freed = Freed::of(bytes, resident);
                pausing.reclaimed(freed, (resident, swapped), self.asked.pause);
            }
            Some((resident, _)) => {
                pausing.stop_instead(self.asked, Some(Freed::of(bytes, resident)));
            }
            None => pausing.stop_instead(self.asked, None),
        }
    }
}

/// Resolves once `pausing` asks the command to pause, with the pause, or
/// to resume, without one; never without `pausing`.
async fn paused(pausing: &mut Option<Pausing>) -> Option<PauseRequest> {
    match pausing {
        Some(pausing) => pausing.changed().await,
        None => std::future::pending().await,
    }
}

/// Whether a command whose scope was gone at its last read was killed for
/// memory: it ended with SIGKILL, `code`, while the slice's count of kills
/// rose from `before`, at the previous read, to `now`.
fn killed_with_the_slice(code: i32, before: Option<u64>, now: Option<u64>) -> bool {
    code == KILLED && matches!((before, now), (Some(before), Some(now)) if now > before)
}

impl Read {
    /// One read of the scope of the command `pid`, `at` after it started:
    /// carry out the pause or resume `asked` for, if any, and tell `using`
    /// and `pausing` what the command holds. Returns the reclaim a new
    /// pause needs.
    fn step(
        &mut self,
        (pid, at): (u32, Duration),
        asked: Option<Option<PauseRequest>>,
        (using, pausing): (Option<&watch::Sender<u64>>, Option<&Pausing>),
    ) -> Option<Reclaim> {
        self.find_scope(pid);
        let was_paused = self.paused;
        let reclaim = match (asked, pausing) {
            (Some(asked), Some(pausing)) => self.pause(asked, pausing),
            _ => None,
        };
        if was_paused && !self.paused {
            self.skip_in_curve(at);
        }
        if self.update(at) {
            self.report((using, pausing));
        }
        reclaim
    }

    /// Tell `using` what the command holds, and `pausing` what it swapped
    /// out and what of it is active page cache.
    fn report(&self, (using, pausing): (Option<&watch::Sender<u64>>, Option<&Pausing>)) {
        if let Some(using) = using {
            using.send_replace(self.held);
        }
        if let Some(pausing) = pausing {
            pausing.swapped(self.swapped);
            pausing.cached(self.cached);
        }
    }

    /// Find the scope of the command `pid` until it has one apart from this
    /// process's.
    fn find_scope(&mut self, pid: u32) {
        if self.scope.is_none() {
            self.scope = oom::scope_of(pid).ok().flatten();
        }
    }

    /// Read the scope once more as its command ended with `code`, `at`
    /// after it started: one gone by then, or never found, counts a kill
    /// when `slice_count`, the slice's count of kills now, shows one since
    /// the previous read.
    fn last(&mut self, code: i32, at: Duration, slice_count: impl FnOnce() -> Option<u64>) {
        let before = self.slice_kills;
        if !self.update(at) && killed_with_the_slice(code, before, slice_count()) {
            self.memory.oom_kills = self.memory.oom_kills.saturating_add(1);
        }
    }

    /// What the reads recorded: nothing for a command found in no scope of
    /// its own, unless it was killed before it was found.
    fn recorded(&self) -> Option<ScopeMemory> {
        (self.scope.is_some() || self.memory.oom_kills > 0).then_some(self.memory)
    }

    /// Freeze the scope for the pause `asked` for, returning the reclaim
    /// that pushes its memory to swap, or thaw it without one. A command
    /// without a scope of its own, one that only stops, or one whose scope
    /// does not freeze, stops instead.
    fn pause(&mut self, asked: Option<PauseRequest>, pausing: &Pausing) -> Option<Reclaim> {
        self.pause += 1;
        let Some(asked) = asked else {
            if let Some(scope) = self.scope.as_ref().filter(|_| self.paused) {
                let _ = control_group::freeze(scope, false);
            }
            self.paused = false;
            return None;
        };
        let frozen = (self.scope.as_ref())
            .filter(|_| !pausing.stops())
            .filter(|scope| control_group::freeze(scope, true).unwrap_or(false));
        let Some(scope) = frozen.cloned() else {
            pausing.stop_instead(asked, None);
            return None;
        };
        self.paused = true;
        Some(Reclaim {
            scope,
            bytes: self.held,
            pause: self.pause,
            asked,
        })
    }

    /// Read the scope and the slice `at` after the command started, adding
    /// the read to the curve, and return whether the scope was there. A
    /// paused scope counts only what stays in RAM, and reads apart what it
    /// swapped out; its curve holds no reading while it is paused.
    fn update(&mut self, at: Duration) -> bool {
        let Some(scope) = &self.scope else {
            return false;
        };
        let held = match self.paused {
            true => control_group::resident(scope),
            false => control_group::working_set(scope),
        };
        let (Ok(Some(kills)), Ok(held)) = (control_group::oom_kills(scope), held) else {
            return false;
        };
        self.swapped = control_group::swapped(scope).ok().flatten().unwrap_or(0);
        self.cached = control_group::active_cache(scope)
            .ok()
            .flatten()
            .unwrap_or(0);
        self.memory.oom_kills = kills;
        self.held = held.unwrap_or(0);
        self.memory.peak = self.memory.peak.max(self.held);
        self.add_to_curve(at);
        self.slice_kills = slice_count();
        true
    }

    /// Add the read `at` after the command started to its curve, with the
    /// CPU time and programs the scope shows: none while it is paused.
    fn add_to_curve(&mut self, at: Duration) {
        if self.paused {
            return self.skip_in_curve(at);
        }
        let Some(scope) = &self.scope else {
            return;
        };
        let cpu_time = control_group::cpu_time(scope).ok().flatten();
        let processes = oom::scope_processes(scope).unwrap_or_default();
        self.curve
            .read(at, self.held, cpu_time, programs(processes));
    }

    /// Count nothing in the curve over the time until `at` after the
    /// command started, nor of the CPU time its scope shows by then: the
    /// time it was paused.
    fn skip_in_curve(&mut self, at: Duration) {
        let Some(scope) = &self.scope else {
            return;
        };
        let cpu_time = control_group::cpu_time(scope).ok().flatten();
        self.curve.skip(at, cpu_time);
    }
}

/// The slice's count of kills, `None` where it cannot be read.
fn slice_count() -> Option<u64> {
    let slice = shoal_core::process::work_slice::control_group()?;
    control_group::oom_kills(&slice).ok().flatten()
}

#[cfg(test)]
mod tests;
