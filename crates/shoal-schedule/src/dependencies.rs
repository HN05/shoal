//! Waits between commands: which running command waits for which other, on
//! what evidence, since when and until when. Detectors report what each
//! look saw; [`Graph`] keeps it and decides what it implies for ranking and
//! admission, reading nothing of the host. `docs/design/queue.md` gives the
//! rules under Waits between commands.
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use shoal_ids::queue_entry_ids::QueueEntryId;

#[cfg(any(test, feature = "test-support"))]
pub mod cases;
mod effects;
pub use effects::{Carried, Effects};

/// A command by its queue ID, which it keeps from its request through its
/// pauses until it ends.
pub type Command = QueueEntryId;

/// How often the detectors look.
pub const LOOK_EVERY: Duration = Duration::from_secs(5);

/// How long a probe lasts without its holder using CPU time: an admission
/// pass to resume the holder, then enough looks to see whether either
/// moves.
pub const PROBE: Duration = Duration::from_secs(30);

/// How long a suspicion and its probe last from its first sighting,
/// however often it is seen again, and how long a pair rests once a
/// suspicion of it lapsed or failed its probe.
pub const SUSPICION: Duration = Duration::from_secs(300);

/// Where a detector saw a wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// The kernel's table of file locks, which names the process holding
    /// each lock and every process blocked on it.
    FileLocks,
    /// A running command that used no CPU time while a command of its
    /// workspace stayed paused.
    Stall,
}

impl Source {
    pub fn strength(self) -> Strength {
        match self {
            Self::FileLocks => Strength::Confirmed,
            Self::Stall => Strength::Suspected,
        }
    }
}

/// How far the evidence for a wait goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Strength {
    /// Circumstances a wait would explain, which prove none.
    Suspected,
    /// The platform reported the wait itself.
    Confirmed,
}

/// What a waiter waits for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Resource {
    /// A file lock, by the device and inode of its file.
    FileLock { device: String, inode: u64 },
    /// Something the evidence does not name.
    Unknown,
}

/// A wait one look saw: processes of `waiter` wait for `holder`. Only those
/// processes wait; the rest of the waiter may go on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Sighting {
    pub waiter: Command,
    pub holder: Command,
    pub resource: Resource,
}

/// What one source saw in one complete look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub source: Source,
    pub sightings: Vec<Sighting>,
}

/// One look of the detectors. A source missing from it, as on a platform
/// that cannot read it or after a failed read, saw nothing, so its waits
/// end: none outlasts its evidence.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    pub readings: Vec<Reading>,
    /// Whether each command used CPU time since the previous look, for the
    /// commands both looks read. Nothing is known of the others.
    pub cpu: HashMap<Command, Cpu>,
}

/// Whether a command's processes used CPU time between two looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cpu {
    Used,
    Idle,
}

/// Whether an admitted command runs or is paused for other work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    Running,
    Paused,
}

/// The admitted commands, each with whether it runs. A wait between
/// commands that are not both here ends.
pub type Present = HashMap<Command, Run>;

/// A wait a source saw, which lasts while it sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wait {
    pub waiter: Command,
    pub holder: Command,
    pub resource: Resource,
    pub source: Source,
    /// When a look first saw it.
    pub since: Instant,
    /// When a suspicion lapses however often it is seen again; none for a
    /// confirmed wait.
    pub lapses: Option<Instant>,
    /// Whether a probe tested a suspicion, which then gets no other.
    probed: bool,
}

impl Wait {
    pub fn strength(&self) -> Strength {
        self.source.strength()
    }

    fn pair(&self) -> Pair {
        (self.waiter.clone(), self.holder.clone())
    }

    fn same(&self, sighting: &Sighting, source: Source) -> bool {
        self.source == source
            && self.waiter == sighting.waiter
            && self.holder == sighting.holder
            && self.resource == sighting.resource
    }
}

/// A reversible test of a suspicion: its paused holder ranks with its
/// waiter until `ends`, so that admission may resume the holder, and the
/// CPU time both then use settles it. It ends with the suspicion at the
/// latest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    pub waiter: Command,
    pub holder: Command,
    pub ends: Instant,
    lapses: Instant,
    /// Whether a look measured both running, so that either could move.
    tested: bool,
    /// Whether the waiter moved once the holder ran, so that the holder
    /// keeps its rank until the suspicion lapses.
    corroborated: bool,
}

impl Probe {
    fn pair(&self) -> Pair {
        (self.waiter.clone(), self.holder.clone())
    }

    /// Take in the CPU time a look at `now` measured of the `waiter` and
    /// the `holder` while both ran, returning whether that corroborated
    /// the suspicion.
    fn measure(&mut self, waiter: Option<Cpu>, holder: Option<Cpu>, now: Instant) -> bool {
        if self.corroborated {
            return false;
        }
        self.tested |= waiter.is_some() && holder.is_some();
        if waiter == Some(Cpu::Used) {
            self.corroborated = true;
            self.ends = self.lapses;
        } else if holder == Some(Cpu::Used) {
            self.ends = self.ends.max((now + PROBE).min(self.lapses));
        }
        self.corroborated
    }
}

/// What a look changed, for the log and for whoever explains a rank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Seen(Wait),
    Ended(Wait),
    /// A suspicion outlasted [`SUSPICION`]; its pair rests as long.
    Lapsed(Wait),
    Probing(Probe),
    /// The waiter moved once the holder ran: the holder keeps ranking with
    /// it until the suspicion lapses.
    Corroborated(Pair),
    /// The holder ran idle while the waiter stayed still, so resuming the
    /// holder frees nothing: the suspicion ends and the pair rests.
    Refuted(Pair),
    /// The holder worked until the suspicion lapsed while the waiter
    /// stayed still, which settles nothing; the pair rests as after a
    /// lapse.
    Outlasted(Pair),
    /// The holder never ran during the probe, which settles nothing.
    Untested(Pair),
    /// The commands wait for each other, so none yields or gets a probe.
    Cycle(Vec<Command>),
}

/// A waiter and its holder.
pub type Pair = (Command, Command);

/// A pair that no suspicion names until `until`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rest {
    pair: Pair,
    until: Instant,
}

/// The waits between the admitted commands and the probes of suspected
/// ones. It lives only in memory: a restarted daemon starts empty and its
/// next look sees again what still holds.
#[derive(Debug, Clone, Default)]
pub struct Graph {
    waits: Vec<Wait>,
    probes: Vec<Probe>,
    resting: Vec<Rest>,
}

impl Graph {
    pub fn waits(&self) -> &[Wait] {
        &self.waits
    }

    pub fn probes(&self) -> &[Probe] {
        &self.probes
    }

    /// Take in `look` of the `present` commands at `now`: settle the
    /// probes, keep the waits it saw and end the rest, report the cycles
    /// they form, then probe the suspicions a probe can test.
    pub fn look(&mut self, look: &Look, present: &Present, now: Instant) -> Vec<Change> {
        let mut changes = Vec::new();
        self.forget_absent(present, now);
        let cycles = effects::cycles(&self.waits);
        self.settle_probes(&look.cpu, present, now, &mut changes);
        self.keep_seen(look, now, present, &mut changes);
        let formed = (effects::cycles(&self.waits).into_iter())
            .filter(|cycle| !cycles.contains(cycle))
            .map(Change::Cycle);
        changes.extend(formed);
        self.start_probes(present, now, &mut changes);
        changes
    }

    /// Forget `command`, which ended or was cancelled, at once rather than
    /// at the next look.
    pub fn forget(&mut self, command: &Command) {
        let names = |pair: &Pair| pair.0 == *command || pair.1 == *command;
        self.waits.retain(|wait| !names(&wait.pair()));
        self.probes.retain(|probe| !names(&probe.pair()));
        self.resting.retain(|rest| !names(&rest.pair));
    }

    fn forget_absent(&mut self, present: &Present, now: Instant) {
        let here = |pair: &Pair| present.contains_key(&pair.0) && present.contains_key(&pair.1);
        self.resting
            .retain(|rest| rest.until > now && here(&rest.pair));
        self.probes.retain(|probe| here(&probe.pair()));
    }

    /// Settle the probes by the `cpu` time a look measured. A waiter
    /// that moves once its holder runs corroborates its suspicion. A holder
    /// that works extends its probe up to the suspicion's lapse, since the
    /// waiter may wait for the end of that work; one that runs idle for a
    /// probe's length refutes it.
    fn settle_probes(
        &mut self,
        cpu: &HashMap<Command, Cpu>,
        present: &Present,
        now: Instant,
        changes: &mut Vec<Change>,
    ) {
        let running = |command: &Command| present.get(command) == Some(&Run::Running);
        for mut probe in std::mem::take(&mut self.probes) {
            let pair = probe.pair();
            let both = running(&probe.waiter) && running(&probe.holder);
            let measured = |command: &Command| cpu.get(command).filter(|_| both).copied();
            if probe.measure(measured(&probe.waiter), measured(&probe.holder), now) {
                changes.push(Change::Corroborated(pair.clone()));
            }
            if probe.ends > now {
                self.probes.push(probe);
                continue;
            }
            if probe.corroborated {
                continue;
            }
            match (probe.tested, probe.ends >= probe.lapses) {
                (false, _) => changes.push(Change::Untested(pair)),
                (true, false) => {
                    self.rest(pair.clone(), now);
                    changes.push(Change::Refuted(pair));
                }
                (true, true) => {
                    self.rest(pair.clone(), now);
                    changes.push(Change::Outlasted(pair));
                }
            }
        }
    }

    fn rest(&mut self, pair: Pair, now: Instant) {
        self.waits
            .retain(|wait| wait.strength() == Strength::Confirmed || wait.pair() != pair);
        self.resting.push(Rest {
            pair,
            until: now + SUSPICION,
        });
    }

    fn resting(&self, pair: &Pair) -> bool {
        self.resting.iter().any(|rest| rest.pair == *pair)
    }

    /// Keep the waits `look` saw again, add those it saw first and end the
    /// rest. A suspicion of a pair a confirmed wait or a rest covers is
    /// left out, and one that lapsed rests its pair.
    fn keep_seen(
        &mut self,
        look: &Look,
        now: Instant,
        present: &Present,
        changes: &mut Vec<Change>,
    ) {
        let mut previous = std::mem::take(&mut self.waits);
        let mut confirmed: HashSet<Pair> = HashSet::new();
        let mut readings: Vec<&Reading> = look.readings.iter().collect();
        readings.sort_by_key(|reading| std::cmp::Reverse(reading.source.strength()));
        for reading in readings {
            let source = reading.source;
            for sighting in &reading.sightings {
                let pair = (sighting.waiter.clone(), sighting.holder.clone());
                let here = present.contains_key(&pair.0) && present.contains_key(&pair.1);
                let suspected = source.strength() == Strength::Suspected;
                let covered = confirmed.contains(&pair) || self.resting(&pair);
                if pair.0 == pair.1 || !here || (suspected && covered) {
                    continue;
                }
                if self.waits.iter().any(|wait| wait.same(sighting, source)) {
                    continue;
                }
                if source.strength() == Strength::Confirmed {
                    confirmed.insert(pair.clone());
                }
                let kept = (previous.iter())
                    .position(|wait| wait.same(sighting, source))
                    .map(|at| previous.swap_remove(at));
                let wait = kept.unwrap_or_else(|| {
                    let wait = Wait {
                        waiter: pair.0.clone(),
                        holder: pair.1.clone(),
                        resource: sighting.resource.clone(),
                        source,
                        since: now,
                        lapses: suspected.then(|| now + SUSPICION),
                        probed: false,
                    };
                    changes.push(Change::Seen(wait.clone()));
                    wait
                });
                if wait.lapses.is_some_and(|lapses| lapses <= now) {
                    self.resting.push(Rest {
                        pair,
                        until: now + SUSPICION,
                    });
                    changes.push(Change::Lapsed(wait));
                    continue;
                }
                self.waits.push(wait);
            }
        }
        changes.extend(previous.into_iter().map(Change::Ended));
        // A confirmed wait ends the probe of its pair, which it settles.
        self.probes
            .retain(|probe| !confirmed.contains(&probe.pair()));
    }

    /// Probe each untested suspicion whose holder is paused while its
    /// waiter runs, one per waiter at a time, so the waiter's progress
    /// tells which holder it was. Commands that wait for each other get
    /// none, since no resume of one lets the others move.
    fn start_probes(&mut self, present: &Present, now: Instant, changes: &mut Vec<Change>) {
        let cycles: HashSet<Command> = effects::cycles(&self.waits).into_iter().flatten().collect();
        let probing: HashSet<Command> = self
            .probes
            .iter()
            .map(|probe| probe.waiter.clone())
            .collect();
        let mut started: HashSet<Command> = HashSet::new();
        for wait in &mut self.waits {
            let testable = wait.strength() == Strength::Suspected
                && !wait.probed
                && present.get(&wait.holder) == Some(&Run::Paused)
                && present.get(&wait.waiter) == Some(&Run::Running)
                && !cycles.contains(&wait.waiter)
                && !probing.contains(&wait.waiter)
                && !started.contains(&wait.waiter);
            let Some(lapses) = wait.lapses.filter(|_| testable) else {
                continue;
            };
            wait.probed = true;
            started.insert(wait.waiter.clone());
            let probe = Probe {
                waiter: wait.waiter.clone(),
                holder: wait.holder.clone(),
                ends: (now + PROBE).min(lapses),
                lapses,
                tested: false,
                corroborated: false,
            };
            changes.push(Change::Probing(probe.clone()));
            self.probes.push(probe);
        }
    }
}

/// The holders each waiter waits for.
fn holders(waits: &[Wait]) -> HashMap<&Command, Vec<&Command>> {
    let mut holders: HashMap<&Command, Vec<&Command>> = HashMap::new();
    for wait in waits {
        let held = holders.entry(&wait.waiter).or_default();
        if !held.contains(&&wait.holder) {
            held.push(&wait.holder);
        }
    }
    holders
}

#[cfg(test)]
mod tests;
