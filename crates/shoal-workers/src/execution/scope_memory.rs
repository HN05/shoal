//! The scope goes with its last process, so a kill whose scope is gone counts
//! by the work slice's count instead.
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use rustix::process::Signal;
use shoal_core::process::{control_group, oom, programs::programs};
use shoal_protocol::protocol::ScopeMemory;
use tokio::{sync::watch, time::Instant};

use super::admission::{PauseRequest, Pausing};
use super::curve_reads::{CurveReads, Measured};
use super::pause_progress::{Progress, Settled};

const INTERVAL: Duration = Duration::from_secs(1);

const KILLED: i32 = 128 + Signal::KILL.as_raw();

/// A kill of the command before its scope is found shows against it.
pub(super) struct Baseline {
    slice_kills: Option<u64>,
}

impl Baseline {
    pub(super) fn read() -> Self {
        Self {
            slice_kills: slice_count(),
        }
    }

    /// The command moves into the scope once its launcher has started it.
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

pub(super) struct Watch {
    read: Arc<Mutex<Read>>,
    /// The curve's steps count from it.
    started: Instant,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Default)]
struct Read {
    scope: Option<PathBuf>,
    memory: ScopeMemory,
    /// The working set left out what the scope swapped out while paused.
    held: u64,
    /// A running scope's working set counts it, and a paused one's leaves it
    /// out.
    swapped: u64,
    /// Active page cache outlasts the command.
    cached: u64,
    paused: bool,
    /// Tells a reclaim whether its pause still stands.
    pause: u64,
    /// None once the reclaim ended.
    progress: Option<Progress>,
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

    /// No memory where it never ran in a scope of its own and no kill shows.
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

struct Reclaim {
    scope: PathBuf,
    bytes: u64,
    progress: Progress,
    /// A later pause or thaw outdates it.
    pause: u64,
    /// A reconnect outdates it too. Its stop names why the scope froze, should
    /// the reclaim fail.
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
            let cached = control_group::active_cache(&scope).ok().flatten();
            let (swapped, cached) = (swapped.unwrap_or(0), cached.unwrap_or(0));
            anyhow::Ok(resident.map(|resident| (resident, swapped, cached)))
        });
        let left = match reclaimed.await {
            Ok(Ok(Some((resident, swapped, cached)))) => {
                let ram = self.progress.freed(resident.saturating_sub(cached));
                let freed = Settled::of(bytes, resident, ram);
                Some((freed, resident, swapped))
            }
            _ => None,
        };
        let mut read = reading.lock().expect("scope reads do not panic");
        if !(read.paused && read.pause == self.pause) {
            return;
        }
        read.progress = None;
        match left {
            Some((freed, resident, swapped)) if freed.is_enough() => {
                pausing.reclaimed(freed, (resident, swapped), self.asked.pause);
            }
            Some((freed, ..)) => pausing.stop_instead(self.asked, Some(freed)),
            None => pausing.stop_instead(self.asked, None),
        }
    }
}

/// Never without `pausing`.
async fn paused(pausing: &mut Option<Pausing>) -> Option<PauseRequest> {
    match pausing {
        Some(pausing) => pausing.changed().await,
        None => std::future::pending().await,
    }
}

/// A kill shows as an exit by SIGKILL while the slice's count of kills rose
/// from `before`, at the previous read, to `now`.
fn killed_with_the_slice(code: i32, before: Option<u64>, now: Option<u64>) -> bool {
    code == KILLED && matches!((before, now), (Some(before), Some(now)) if now > before)
}

impl Read {
    /// Returns the reclaim a new pause needs.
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

    fn report(&self, (using, pausing): (Option<&watch::Sender<u64>>, Option<&Pausing>)) {
        if let Some(using) = using {
            using.send_replace(self.held);
        }
        if let Some(pausing) = pausing {
            pausing.swapped(self.swapped);
            pausing.cached(self.cached);
        }
    }

    /// Looks until the command has a scope apart from this process's.
    fn find_scope(&mut self, pid: u32) {
        if self.scope.is_none() {
            self.scope = oom::scope_of(pid).ok().flatten();
        }
    }

    /// A scope gone by then, or never found, counts a kill when `slice_count`
    /// shows one since the previous read.
    fn last(&mut self, code: i32, at: Duration, slice_count: impl FnOnce() -> Option<u64>) {
        let before = self.slice_kills;
        if !self.update(at) && killed_with_the_slice(code, before, slice_count()) {
            self.memory.oom_kills = self.memory.oom_kills.saturating_add(1);
        }
    }

    /// Records nothing for a command found in no scope of its own, unless it
    /// was killed before it was found.
    fn recorded(&self) -> Option<ScopeMemory> {
        (self.scope.is_some() || self.memory.oom_kills > 0).then_some(self.memory)
    }

    /// A command without a scope of its own, one that only stops, or one whose
    /// scope does not freeze, stops instead.
    fn pause(&mut self, asked: Option<PauseRequest>, pausing: &Pausing) -> Option<Reclaim> {
        self.pause += 1;
        let Some(asked) = asked else {
            if let Some(scope) = self.scope.as_ref().filter(|_| self.paused) {
                let _ = control_group::freeze(scope, false);
            }
            self.paused = false;
            if let Some(freed) = self.progress.take().and_then(Progress::cut_short) {
                pausing.cut_short(freed);
            }
            return None;
        };
        let frozen = (self.scope.as_ref())
            .filter(|_| !pausing.stops())
            .filter(|scope| control_group::freeze(scope, true).unwrap_or(false));
        let Some(scope) = frozen.cloned() else {
            pausing.stop_instead(asked, None);
            return None;
        };
        let progress = Progress::begin(self.in_ram(), self.swapped);
        self.progress = Some(progress);
        self.paused = true;
        Some(Reclaim {
            scope,
            bytes: self.held,
            progress,
            pause: self.pause,
            asked,
        })
    }

    /// Returns whether the scope was there. A paused scope counts only what
    /// stays in RAM, and reads apart what it swapped out; its curve holds no
    /// reading while it is paused.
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
        let left = self.in_ram();
        if let Some(progress) = &mut self.progress {
            progress.read(left);
        }
        self.add_to_curve(at);
        self.slice_kills = slice_count();
        true
    }

    /// What its latest reading held in RAM and leaves with the command.
    fn in_ram(&self) -> u64 {
        let swapped = match self.paused {
            true => 0,
            false => self.swapped,
        };
        (self.held.saturating_sub(swapped)).saturating_sub(self.cached)
    }

    /// Adds nothing while the scope is paused.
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

    /// The time it was paused.
    fn skip_in_curve(&mut self, at: Duration) {
        let Some(scope) = &self.scope else {
            return;
        };
        let cpu_time = control_group::cpu_time(scope).ok().flatten();
        self.curve.skip(at, cpu_time);
    }
}

fn slice_count() -> Option<u64> {
    let slice = shoal_core::process::work_slice::control_group()?;
    control_group::oom_kills(&slice).ok().flatten()
}

#[cfg(test)]
mod tests;
