//! Building a run's curve from what it reads while it runs.
use std::{collections::BTreeSet, time::Duration};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    curve::{Curve, MAX_STEPS, Step},
    fifo::FifoUse,
    programs::{self, Programs},
};

/// The step of a run read every second, as the wrapper reads a command and
/// the daemon a seed build.
pub const READ_STEP: Duration = Duration::from_secs(5);

/// A run's curve as the run builds it, which it keeps until it ends. Once a
/// reading falls past [`MAX_STEPS`] steps, the step doubles and each pair of
/// steps merges into one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "StoredRecording", into = "StoredRecording")]
#[schemars(with = "StoredRecording")]
pub struct Recording {
    step_seconds: u64,
    /// What the readings of each step found, `None` for a step without one.
    steps: Vec<Option<Gathered>>,
    /// When the latest reading was made, in milliseconds since the run
    /// started, from which the next reading's cores count.
    read_ms: u64,
    /// How long the run was paused, in milliseconds.
    paused_ms: u64,
}

/// The longest step a recording that crosses the wrapper's socket may
/// have: its steps then span at most [`u32::MAX`] seconds, far beyond any
/// run, so the times a forecast adds from them cannot overflow.
const LONGEST_SENT_STEP: u64 = u32::MAX as u64 / MAX_STEPS as u64;

/// A [`Recording`] as it crosses the wrapper's socket, which a wrapper
/// could send with a step a recording never has.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredRecording {
    step_seconds: u64,
    steps: Vec<Option<Gathered>>,
    read_ms: u64,
    /// A wrapper from before Shoal kept it sends none.
    #[serde(default)]
    paused_ms: u64,
}

impl TryFrom<StoredRecording> for Recording {
    type Error = String;

    fn try_from(stored: StoredRecording) -> Result<Self, String> {
        if !(1..=LONGEST_SENT_STEP).contains(&stored.step_seconds) {
            return Err(format!(
                "a recording's steps last from a second to {LONGEST_SENT_STEP} seconds"
            ));
        }
        if stored.steps.len() > MAX_STEPS {
            return Err(format!("a recording holds at most {MAX_STEPS} steps"));
        }
        Ok(Self {
            step_seconds: stored.step_seconds,
            steps: stored.steps,
            read_ms: stored.read_ms,
            paused_ms: stored.paused_ms,
        })
    }
}

impl From<Recording> for StoredRecording {
    fn from(recording: Recording) -> Self {
        Self {
            step_seconds: recording.step_seconds,
            steps: recording.steps,
            read_ms: recording.read_ms,
            paused_ms: recording.paused_ms,
        }
    }
}

/// What the readings of one step found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct Gathered {
    /// The most memory a reading found, in bytes.
    memory: u64,
    /// The CPU time the readings counted, in milliseconds.
    cpu_ms: u64,
    /// The time over which they counted it, in milliseconds.
    counted_ms: u64,
    /// The highest concurrency a reading found.
    concurrency: Option<u32>,
    /// The most processes of each program a reading found, as a step keeps
    /// them.
    programs: Programs,
    fifo: FifoUse,
}

/// What a run held, used and ran when it was read.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// How long after the run started it was read.
    pub at: Duration,
    /// The memory it held, in bytes.
    pub memory: u64,
    /// The CPU it used, `None` where that could not be read.
    pub cpu: Option<Cpu>,
    /// The jobs Shoal let it run at once, `None` where Shoal gave it no
    /// concurrency.
    pub concurrency: Option<u32>,
    /// The programs its processes ran.
    pub programs: Programs,
    pub fifo: FifoUse,
}

/// The CPU a run used.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cpu {
    /// The CPU time it used `over` the time since a [`CpuCounter`] last
    /// counted, which a reading without CPU leaves out.
    Counted { used: Duration, over: Duration },
    /// The cores it used on average since its previous reading, as a
    /// sampler that reads it on its own schedule measures them.
    Cores(f64),
}

impl Recording {
    /// A recording without a reading, in steps of `step`, at least a second.
    pub fn new(step: Duration) -> Self {
        Self {
            step_seconds: step.as_secs().max(1),
            steps: Vec::new(),
            read_ms: 0,
            paused_ms: 0,
        }
    }

    /// Add `reading` to the step it falls in, doubling the step until that
    /// is one of the first [`MAX_STEPS`].
    pub fn record(&mut self, reading: Reading) {
        let at = millis(reading.at);
        let since_ms = at.saturating_sub(self.read_ms);
        self.read_ms = self.read_ms.max(at);
        let (cpu_ms, counted_ms) = reading.cpu.map_or((0, 0), |cpu| counted(cpu, since_ms));
        let gathered = Gathered {
            memory: reading.memory,
            cpu_ms,
            counted_ms,
            concurrency: reading.concurrency,
            programs: programs::kept(reading.programs),
            fifo: reading.fifo,
        };
        let index = self.index_at(at);
        if self.steps.len() <= index {
            self.steps.resize(index + 1, None);
        }
        let step = &mut self.steps[index];
        *step = Some(match step.take() {
            Some(earlier) => earlier.and(gathered),
            None => gathered,
        });
    }

    /// Count nothing over the time until `at` after the start, as while the
    /// run was paused, so the steps it covers hold no reading and the next
    /// reading's CPU counts from `at`.
    pub fn skip(&mut self, at: Duration) {
        let at = millis(at);
        let skipped = at.saturating_sub(self.read_ms);
        self.paused_ms = self.paused_ms.saturating_add(skipped);
        self.read_ms = self.read_ms.max(at);
    }

    /// How long the run was paused so far.
    pub fn paused(&self) -> Duration {
        Duration::from_millis(self.paused_ms)
    }

    /// How long after the run started its latest reading, or the time it
    /// skipped, ended; none before its first reading.
    pub fn latest(&self) -> Option<Duration> {
        (!self.steps.is_empty()).then(|| Duration::from_millis(self.read_ms))
    }

    /// The curve the readings so far make, naming the programs
    /// [`programs::named`] keeps.
    pub fn curve(&self) -> Curve {
        let gathered = self.steps.iter().flatten();
        let named = programs::named(gathered.map(|step| &step.programs));
        let steps = (self.steps.iter()).map(|step| step.as_ref().map(|step| step.step(&named)));
        Curve::new(self.step_seconds, steps.collect())
    }

    /// The step `at` milliseconds after the start falls in, once the step
    /// is long enough that it is one of the first [`MAX_STEPS`].
    fn index_at(&mut self, at: u64) -> usize {
        loop {
            let index = at / self.step_seconds.saturating_mul(1000);
            match usize::try_from(index) {
                Ok(index) if index < MAX_STEPS => return index,
                _ => self.halve(),
            }
        }
    }

    /// Double the step, merging each pair of steps into one.
    fn halve(&mut self) {
        let pairs = self.steps.chunks(2);
        self.steps = pairs
            .map(|pair| pair.iter().flatten().cloned().reduce(Gathered::and))
            .collect();
        self.step_seconds = self.step_seconds.saturating_mul(2);
    }
}

impl Gathered {
    /// What `self` and `other`, the readings of two steps or of one, found
    /// together: the higher memory, concurrency and count of each program,
    /// the CPU over both, and what both show of the fifo.
    fn and(self, other: Self) -> Self {
        Self {
            memory: self.memory.max(other.memory),
            cpu_ms: self.cpu_ms.saturating_add(other.cpu_ms),
            counted_ms: self.counted_ms.saturating_add(other.counted_ms),
            concurrency: self.concurrency.max(other.concurrency),
            programs: programs::merged(self.programs, other.programs),
            fifo: self.fifo.and(other.fifo),
        }
    }

    /// The step a curve that names the programs `named` keeps of what the
    /// readings found.
    fn step(&self, named: &BTreeSet<String>) -> Step {
        let millicores = (self.counted_ms > 0).then(|| {
            let mean = u128::from(self.cpu_ms) * 1000 / u128::from(self.counted_ms);
            u32::try_from(mean).unwrap_or(u32::MAX)
        });
        Step {
            memory: self.memory,
            millicores,
            concurrency: self.concurrency,
            programs: (self.programs.iter())
                .filter(|(name, _)| named.contains(*name))
                .map(|(name, count)| (name.clone(), *count))
                .collect(),
            fifo: self.fifo,
        }
    }
}

/// The CPU time `cpu` stands for and the time it was used over, both in
/// milliseconds, read `since_ms` milliseconds after the previous reading.
fn counted(cpu: Cpu, since_ms: u64) -> (u64, u64) {
    match cpu {
        Cpu::Counted { used, over } => (millis(used), millis(over)),
        // Saturates, and a negative or NaN rate counts as none.
        Cpu::Cores(cores) => ((cores * since_ms as f64).round() as u64, since_ms),
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// Turns a counter of a run's CPU time since its start into the cores each
/// reading of it shows. It keeps when it last read the counter, so a
/// reading that could not read it, between two that could, changes nothing
/// of what they show.
///
/// It counts only past the highest total it counted, since a process
/// tree's counter falls while children are reaped between their parents'
/// reads and their own, as `docs/design/queue.md` says under Curves.
#[derive(Debug, Default)]
pub struct CpuCounter {
    counted: Duration,
    /// How long after the run started it counted that.
    at: Duration,
}

impl CpuCounter {
    /// A counter of processes that started `at` after the run did, whose
    /// CPU time counts from none there, as a seed build's later step's.
    pub fn starting(at: Duration) -> Self {
        Self {
            counted: Duration::ZERO,
            at,
        }
    }

    /// The CPU the run used since this counted, as its counter shows
    /// `total` now, `at` after the run started; `None` while the counter is
    /// below what it counted, which tells nothing of the CPU the run used.
    pub fn used(&mut self, at: Duration, total: Duration) -> Option<Cpu> {
        let used = total.checked_sub(self.counted)?;
        let over = at.saturating_sub(self.at);
        self.skip(at, total);
        Some(Cpu::Counted { used, over })
    }

    /// Count none of the CPU time its counter shows up to `total`, `at`
    /// after the run started, as a run paused since its previous reading
    /// used before it froze.
    pub fn skip(&mut self, at: Duration, total: Duration) {
        self.counted = self.counted.max(total);
        self.at = self.at.max(at);
    }
}

#[cfg(test)]
mod tests;
