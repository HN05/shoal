//! Memory admission from the daemon's memory, disk and CPU readings.
//! `docs/design/queue.md` says what each reading admits and why.
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use crate::config::overload::Overload;
use crate::daemon::Memory;
use crate::fsutil;
use crate::model::{HeldBy, MissingReading};
use crate::process::load;
pub use shoal_protocol::executions::STAGGER;

pub use cap::MachineCap;
pub use hold::machine_hold;

/// How long an agent runs before its memory counts as a settled agent's.
pub const SETTLES_IN: Duration = Duration::from_secs(3 * 60);
/// What a build without an estimate counts at before any agent has settled.
const ASSUMED_BUILD_MEMORY: u64 = 2 << 30;
/// The least a build without an estimate counts at.
const MIN_UNESTIMATED_BUILD_MEMORY: u64 = 1 << 30;

#[derive(Debug, Clone, PartialEq)]
pub struct HostSample {
    pub memory: MemoryState,
    /// The bytes new work may use before memory reaches its warning
    /// threshold; `None` without a reading.
    pub memory_room: Option<u64>,
    /// The filesystem with the least free space, none with disk protection
    /// off or where no filesystem could be read.
    pub disk: Option<DiskFree>,
    /// The bytes below the warning threshold that memory outside Shoal's
    /// work leaves at its reading plus its margin, which the work's own
    /// memory leaves out; `None` without a reading of the work.
    pub outside_room: Option<u64>,
    /// The bytes by which the reserve passes what the machine's RAM
    /// leaves, which `memory_room` counts as none.
    pub reserve_short: u64,
    /// The bytes of `memory_room` that swap on disk leaves by holding what
    /// the running builds have yet to use, which they keep, and whether new
    /// builds may take them.
    pub lent: Lent,
}

/// What swap on disk holds of what the running jobs, commands and seed
/// builds have yet to use of their central predictions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Lent {
    pub bytes: u64,
    /// Whether new builds may take them, as while the CPU has idle cores.
    pub to_new_builds: bool,
}

impl HostSample {
    /// The lent bytes of `memory_room` that new builds may take.
    fn lent_to_new_builds(&self) -> u64 {
        match self.lent.to_new_builds {
            true => self.lent.bytes,
            false => 0,
        }
    }

    /// The room of a machine where nothing that admission waits for runs.
    fn idle(&self) -> Room {
        Room::Idle {
            beside: self.outside_room,
        }
    }
}

/// The free space of the filesystem that holds `path`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskFree {
    pub path: PathBuf,
    pub free: u64,
}

pub use shoal_daemon_base::jobs::JobCost;

/// Memory against the overload levels, as admission reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryState {
    /// Past no warning level and below every recovery level: builds start
    /// as room allows.
    Healthy,
    /// Past a warning level, or not yet back below every recovery level:
    /// builds wait, agents start.
    Unhealthy,
    /// Past a stop level, or stall past its own before it has held: nothing
    /// starts.
    Critical,
    /// The reading failed: nothing starts.
    Unavailable(MissingReading),
}

/// The agents and CI jobs holding slots, and what the running builds have
/// yet to use. An agent's memory counts only as the machine's reading holds
/// it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Agents {
    /// Every slot, including stopped agents awaiting resume.
    pub total: u32,
    /// Pooled reservations, starting entries and running agents.
    pub active: u32,
    /// Jobs starting or running.
    pub jobs: u32,
    /// The granted pooled CI jobs among the jobs, which have yet to start.
    pub granted_jobs: u32,
    /// The memory the workspaces of agents running for at least
    /// [`SETTLES_IN`] used at the latest sample, and how many it counts.
    pub settled_memory: u64,
    pub measured: u32,
    /// The memory the jobs starting or running have yet to use of their
    /// central predictions: what each is expected to use beyond what its
    /// workspace holds now, less what its margin has left.
    pub job_reservation: u64,
    /// Commands and seed builds running.
    pub commands: u32,
    /// The memory the commands and seed builds running have yet to use of
    /// their central predictions: what each is expected to use beyond what
    /// it holds now, less what its margin has left.
    pub command_reservation: u64,
    /// What the running builds' margins have left, pooled as
    /// [`pooled_margin`] says: the reserve their mispredictions take
    /// together.
    pub margin_reserve: u64,
    /// Time since the newest agent, job or start began.
    pub newest: Option<Duration>,
}

/// What one used slot, or one command or seed build, does to measured
/// memory.
#[derive(Debug, Clone, Copy, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "a machine runs a few jobs at once"
)]
pub enum Activity {
    /// An admitted start whose agent has not registered, since this long.
    Starting(Duration),
    /// A pooled start this machine bids for or won, which has yet to start.
    Pooled,
    /// A connected agent, running for `age`, whose workspace used `memory`
    /// at the latest usage sample, `None` without one.
    Running { age: Duration, memory: Option<u64> },
    /// An agent awaiting reattachment or resume, which runs nothing here.
    Stopped,
    /// A pooled CI job the hub granted this machine, which has yet to
    /// start. It counts as a job, but the target set claims its memory in
    /// its band rather than reserving it, so running work makes room for
    /// it, and it staggers nothing.
    GrantedJob,
    /// A CI job admitted this long ago, expected to use `cost`, whose
    /// workspace holds `memory` now, as its peaks count it, `None` where it
    /// cannot be read, `outlasting` of it what its end frees no RAM of, its
    /// swap and active page cache, none where nothing reads that.
    Job {
        age: Duration,
        cost: JobCost,
        memory: Option<u64>,
        outlasting: Option<u64>,
    },
    /// A command or seed build expected to use `expected` bytes, `margin`
    /// of them for how far its predictions miss, none while its estimate is
    /// unknown, which holds `using` now. Its reservation counts its whole
    /// expected memory from its start, so it staggers no start.
    Measured {
        expected: Option<u64>,
        margin: u64,
        using: u64,
    },
    /// A command higher-ranked work paused, whose memory in RAM the reading
    /// holds. It reserves nothing and counts as no running command, so the
    /// first command, its resume among them, may start beside it.
    Paused,
}

/// The memory the target set fills: what is left free below the warning
/// threshold once the running work uses what it is expected to, or by how
/// much that passes it, what a build without an estimate counts at, and the
/// lent bytes beside the free memory that only new builds may claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub free: u64,
    pub deficit: u64,
    pub unestimated: u64,
    pub builds_only: u64,
}

pub fn cores() -> u32 {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    u32::try_from(cores).unwrap_or(u32::MAX)
}

/// The target set's budget beside `agents`, whatever an idle machine or
/// the stagger lets start: none where readings or disk hold every start,
/// or past a memory warning, which no displacement may get around.
pub fn budget(sample: &HostSample, agents: Agents, settings: &Overload) -> Option<Budget> {
    if sample.memory != MemoryState::Healthy || disk_low(sample.disk.as_ref(), settings) {
        return None;
    }
    let room = sample.memory_room?;
    let reserved = (agents.reserved_memory()).saturating_add(sample.reserve_short);
    let free = |lent: u64| {
        (room.saturating_sub(sample.lent.bytes))
            .saturating_add(lent)
            .saturating_sub(reserved)
    };
    Some(Budget {
        free: free(0),
        deficit: reserved.saturating_sub(room),
        unestimated: agents.unestimated_build(),
        builds_only: free(sample.lent_to_new_builds()) - free(0),
    })
}

/// What the machine's readings leave for an agent's start, which waits for
/// no memory: its own counts once the reading holds it.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentRoom {
    /// Nothing starts until the last start is [`STAGGER`] old.
    Staggered,
    /// Nothing starts: memory is critical or unread, or disk is past its
    /// warning.
    Held(HeldBy),
    /// Low disk holds every start but the first on an idle machine.
    OneOnly,
    Open,
}

impl AgentRoom {
    pub fn fits(&self) -> Result<(), Unfit> {
        match self {
            Self::Staggered => Err(None),
            Self::Held(held) => Err(Some(held.clone())),
            Self::OneOnly | Self::Open => Ok(()),
        }
    }

    /// What is left once a start takes this room within one admission pass.
    pub fn after_start(self) -> Self {
        match self {
            Self::OneOnly => Self::Staggered,
            room => room,
        }
    }
}

/// What measured memory and disk leave for a job's, a command's or a seed
/// build's start.
#[derive(Debug, Clone, PartialEq)]
pub enum Room {
    /// Nothing starts beside the first build of an idle machine.
    Staggered,
    /// Nothing starts: memory is critical or unread, or disk is past its
    /// warning.
    Held(HeldBy),
    /// A warning holds builds until memory recovers, even with a
    /// reservation. One without an estimate counts at `unestimated`.
    Unhealthy { unestimated: u64 },
    /// No build runs or starts, so one starts whatever Shoal's work holds,
    /// where it fits in what memory outside the work leaves, `beside`, none
    /// where that is unknown.
    Idle { beside: Option<u64> },
    /// The bytes of memory left below the warning threshold once each
    /// running build uses what it has yet to use, or by how much that
    /// passes it, and what a build without an estimate counts at.
    Free {
        memory: u64,
        deficit: u64,
        unestimated: u64,
    },
}

/// The machine's busy CPU, niced time included, averaged over the CPU
/// warning's window, `None` until a reading spans it, and that warning's
/// level, at which a job beside running ones waits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cpu {
    pub busy: Option<f64>,
    pub level: u8,
}

impl Cpu {
    /// Whether the CPU stayed below its warning level over the window, so
    /// more work runs beside the running work rather than slowing it.
    pub fn has_idle_cores(self) -> bool {
        self.busy.is_some_and(|busy| busy < f64::from(self.level))
    }

    /// Whether a job fits beside `running` jobs: the first whatever the CPU
    /// reads, so agents' load never starves jobs, and a further one only
    /// below the level.
    pub fn fits_job(self, running: u32) -> Result<(), HeldBy> {
        if running == 0 {
            return Ok(());
        }
        match self.busy {
            None => Err(HeldBy::Reading {
                reading: MissingReading::Cpu,
            }),
            Some(busy) if busy >= f64::from(self.level) => Err(HeldBy::Cpu {
                busy: busy as u8,
                level: self.level,
            }),
            Some(_) => Ok(()),
        }
    }
}

/// Why a start does not fit: what holds it, `None` for the stagger, which is
/// too brief to report.
pub type Unfit = Option<HeldBy>;

impl Room {
    /// Whether a job expected to use `cost` fits.
    pub fn fits_job(&self, cost: JobCost) -> Result<(), Unfit> {
        self.fits(cost.memory())
    }

    pub fn fits_without_more_memory(&self) -> Result<(), Unfit> {
        match self {
            Self::Free { .. } => Ok(()),
            _ => self.fits(None),
        }
    }

    /// Whether a command or seed build expected to use `expected`, none
    /// while its estimate is unknown, fits.
    pub fn fits_measured(&self, expected: Option<u64>) -> Result<(), Unfit> {
        self.fits(expected)
    }

    /// Whether a build of `footprint`, where it is known, fits beside
    /// memory outside Shoal's work, which an idle machine's start leaves no
    /// more room than any other. Its margin gives way where only its
    /// central prediction fits: the bytes it may use then come back.
    pub fn fits_beside_outside(&self, footprint: Option<Footprint>) -> Result<Option<u64>, Unfit> {
        match (self, footprint) {
            (Self::Idle { beside: Some(left) }, Some(footprint)) => footprint.beside(*left),
            _ => Ok(None),
        }
    }

    /// What is left once a build expected to use `memory`, none while its
    /// estimate is unknown, starts in this room within one admission pass:
    /// less memory, and nothing more beside one an idle machine started.
    pub fn after_start(self, memory: Option<u64>) -> Self {
        match self {
            Self::Free {
                memory: left,
                deficit,
                unestimated,
            } => {
                let started = memory.unwrap_or(unestimated);
                Self::Free {
                    memory: left.saturating_sub(started),
                    deficit: deficit.saturating_add(started.saturating_sub(left)),
                    unestimated,
                }
            }
            Self::Idle { .. } => Self::Staggered,
            room => room,
        }
    }

    /// Whether a build using `memory`, none while its estimate is unknown,
    /// fits.
    fn fits(&self, memory: Option<u64>) -> Result<(), Unfit> {
        let (left, unestimated) = match *self {
            Self::Staggered => return Err(None),
            Self::Held(ref held) => return Err(Some(held.clone())),
            Self::Idle { .. } => return Ok(()),
            Self::Unhealthy { unestimated } => (0, unestimated),
            Self::Free {
                memory,
                unestimated,
                ..
            } => (memory, unestimated),
        };
        let needed = memory.unwrap_or(unestimated);
        match needed < left {
            true => Ok(()),
            false => Err(Some(HeldBy::Memory {
                needed,
                left,
                whole_machine: false,
            })),
        }
    }
}

/// What a job, command or seed build needs beside memory outside Shoal's
/// work: all it is expected to use, and the central prediction that its
/// margin gives way to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Footprint {
    pub whole: u64,
    pub central: u64,
}

impl Footprint {
    pub fn of(estimate: &shoal_protocol::runs::Estimate) -> Self {
        Self {
            whole: estimate.memory,
            central: estimate.central(),
        }
    }

    /// The footprint of a build that holds `bytes` already.
    pub fn at_least(self, bytes: u64) -> Self {
        Self {
            whole: self.whole.max(bytes),
            central: self.central.max(bytes),
        }
    }

    pub fn capped(self, cap: MachineCap) -> Self {
        Self {
            whole: cap.memory(self.whole),
            central: cap.memory(self.central),
        }
    }

    /// Whether it fits in the `left` bytes that memory outside Shoal's
    /// work leaves: whole, or with its margin given way, which leaves it
    /// `left` to use.
    fn beside(self, left: u64) -> Result<Option<u64>, Unfit> {
        if self.whole <= left {
            return Ok(None);
        }
        if self.central <= left {
            return Ok(Some(left));
        }
        Err(Some(HeldBy::Memory {
            needed: self.central,
            left,
            whole_machine: false,
        }))
    }
}

impl Agents {
    pub fn count(activities: impl IntoIterator<Item = Activity>) -> Self {
        let activities: Vec<Activity> = activities.into_iter().collect();
        let mut agents = Self::default();
        for activity in &activities {
            agents.add(*activity);
        }
        let unestimated = agents.unestimated_build();
        let jobs: Vec<YetToUse> = (activities.iter())
            .filter_map(|activity| job_yet_to_use(*activity, unestimated))
            .collect();
        let commands: Vec<YetToUse> = (activities.iter())
            .filter_map(|activity| command_yet_to_use(*activity, unestimated))
            .collect();
        agents.job_reservation = jobs.iter().map(|left| left.central).sum();
        agents.command_reservation = commands.iter().map(|left| left.central).sum();
        agents.margin_reserve = pooled_margin(jobs.iter().chain(&commands).map(|left| left.margin));
        agents
    }

    /// Count one used slot, or a command or seed build, which holds none.
    fn add(&mut self, activity: Activity) {
        if activity == Activity::Paused {
            return;
        }
        if let Activity::Measured { .. } = activity {
            self.commands += 1;
            return;
        }
        self.total += 1;
        if activity == Activity::GrantedJob {
            (self.jobs, self.granted_jobs) = (self.jobs + 1, self.granted_jobs + 1);
            return;
        }
        let age = match activity {
            Activity::Starting(age) => {
                self.active += 1;
                age
            }
            Activity::Pooled => {
                self.active += 1;
                return;
            }
            Activity::Running { age, memory } => {
                self.active += 1;
                if let Some(memory) = memory.filter(|_| age >= SETTLES_IN) {
                    self.settled_memory = self.settled_memory.saturating_add(memory);
                    self.measured += 1;
                }
                age
            }
            Activity::Job { age, .. } => {
                self.jobs += 1;
                age
            }
            Activity::Measured { .. }
            | Activity::Paused
            | Activity::Stopped
            | Activity::GrantedJob => return,
        };
        self.newest = Some(self.newest.map_or(age, |newest| newest.min(age)));
    }

    /// What the settled agents' workspaces use on average, none before any
    /// has settled.
    pub fn settled_average(&self) -> Option<u64> {
        self.settled_memory.checked_div(u64::from(self.measured))
    }

    /// What a build without an estimate counts at: the settled agents'
    /// average, at least [`MIN_UNESTIMATED_BUILD_MEMORY`], or
    /// [`ASSUMED_BUILD_MEMORY`] before any has settled.
    pub fn unestimated_build(&self) -> u64 {
        (self.settled_average()).map_or(ASSUMED_BUILD_MEMORY, |average| {
            average.max(MIN_UNESTIMATED_BUILD_MEMORY)
        })
    }

    /// What the running jobs, commands and seed builds have yet to use of
    /// their central predictions.
    pub fn central_reservation(&self) -> u64 {
        self.job_reservation
            .saturating_add(self.command_reservation)
    }

    /// The memory the jobs, the commands and the seed builds are expected
    /// to use beyond what the machine's reading holds.
    fn reserved_memory(&self) -> u64 {
        (self.central_reservation()).saturating_add(self.margin_reserve)
    }
}

/// What a running build has yet to use: of its central prediction, and of
/// its margin, which it uses last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct YetToUse {
    central: u64,
    margin: u64,
}

impl YetToUse {
    /// What a build expected to use `expected` bytes, `margin` of them for
    /// how far its predictions miss, that holds `using` has yet to use.
    fn of(expected: u64, margin: u64, using: u64) -> Self {
        let margin = unused_margin(expected, margin, using);
        Self {
            central: expected.saturating_sub(using) - margin,
            margin,
        }
    }
}

/// What the job `activity` has yet to use, counted at `unestimated` before
/// it has an estimate, less what its workspace holds now, the whole
/// of it without a reading. The machine's memory reading already holds
/// what a job uses.
fn job_yet_to_use(activity: Activity, unestimated: u64) -> Option<YetToUse> {
    let Activity::Job { cost, memory, .. } = activity else {
        return None;
    };
    let margin = cost.estimate.and_then(|estimate| estimate.margin);
    let margin = margin.map_or(0, |margin| margin.memory);
    let expected = cost.memory().unwrap_or(unestimated);
    Some(YetToUse::of(expected, margin, memory.unwrap_or(0)))
}

/// What the command or seed build `activity` has yet to use, counted at
/// `unestimated` while its estimate is unknown, less what it holds now.
fn command_yet_to_use(activity: Activity, unestimated: u64) -> Option<YetToUse> {
    let Activity::Measured {
        expected,
        margin,
        using,
    } = activity
    else {
        return None;
    };
    Some(YetToUse::of(expected.unwrap_or(unestimated), margin, using))
}

/// The reserve that builds whose margins have `margins` left take together
/// for their mispredictions: the root of the sum of their squares, as
/// independent misses add. Each margin covers nine in ten of its own key's
/// misses, and the sum of the margins would reserve for every build
/// missing at once. One build keeps its whole margin.
pub fn pooled_margin(margins: impl IntoIterator<Item = u64>) -> u64 {
    PooledMargins::of(margins).pool()
}

/// Margins as [`pooled_margin`] pools them, from which builds leave as
/// they end, whatever their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PooledMargins(u128);

impl PooledMargins {
    pub fn of(margins: impl IntoIterator<Item = u64>) -> Self {
        Self((margins.into_iter()).fold(0, |sum, margin| sum.saturating_add(square(margin))))
    }

    pub fn remove(&mut self, margins: impl IntoIterator<Item = u64>) {
        for margin in margins {
            self.0 = self.0.saturating_sub(square(margin));
        }
    }

    pub fn pool(self) -> u64 {
        u64::try_from(self.0.isqrt()).unwrap_or(u64::MAX)
    }
}

fn square(bytes: u64) -> u128 {
    u128::from(bytes) * u128::from(bytes)
}

/// What a build whose margin is `margin` adds to the reserve that running
/// builds' margins pooled into `pool` take.
pub fn added_to_pool(pool: u64, margin: u64) -> u64 {
    pooled_margin([pool, margin]).saturating_sub(pool)
}

/// What a build expected to use `expected` bytes, `margin` of them for how
/// far its predictions miss, that holds `using` has yet to use of its
/// margin, which it uses last.
pub fn unused_margin(expected: u64, margin: u64, using: u64) -> u64 {
    margin.min(expected.saturating_sub(using))
}

/// One reading of the machine's memory as admission takes it.
#[derive(Debug)]
pub enum MemoryRead {
    /// Memory protection is off, which reads nothing.
    Off,
    /// The reading failed.
    Failed,
    Read(Box<load::MemoryReading>),
}

/// Read the memory `memory` reads, with the swap on disk that paused
/// commands hold, `set_aside`, unused in the work's.
pub fn read_memory(
    settings: &Overload,
    memory: &(impl Memory + ?Sized),
    set_aside: u64,
) -> MemoryRead {
    if !settings.memory.enabled {
        return MemoryRead::Off;
    }
    match memory.read_memory(&settings.memory_levels(), set_aside) {
        Ok(reading) => MemoryRead::Read(Box::new(reading)),
        Err(_) => MemoryRead::Failed,
    }
}

impl MemoryRead {
    /// What the machine's work may use in all: the least that the
    /// machine's memory, and the work's under its limit, hold below the
    /// warning threshold. None without a reading.
    pub fn cap(&self, settings: &Overload) -> MachineCap {
        let Self::Read(reading) = self else {
            return MachineCap::default();
        };
        let machine = below_warning(reading.memory.total, settings);
        let work = match reading.work {
            Some(load::WorkMemory::Read { memory, .. }) => below_warning(memory.total, settings),
            Some(load::WorkMemory::Unread) | None => machine,
        };
        MachineCap::at(machine.min(work))
    }
}

/// What admission keeps free in RAM beyond what the running work is
/// expected to use, against what the machine reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reserve {
    /// The bytes of the running work's margins that free swap on disk
    /// holds, which the machine's RAM then leaves for new work.
    pub covered: u64,
    /// The bytes of what the running builds have yet to use that free swap
    /// on disk holds, which the machine's RAM leaves to them.
    pub lent: Lent,
    /// The margin by which memory outside Shoal's work may grow past what
    /// it reads.
    pub outside: u64,
}

impl Reserve {
    /// The bytes of `room`, the RAM free below the warning threshold, that
    /// new work may use with this reserve kept.
    pub fn room_left(self, room: u64) -> u64 {
        room.saturating_add(self.held_in_swap())
            .saturating_sub(self.outside)
    }

    /// The bytes of `room` that the lent bytes add to what new work may
    /// use with this reserve kept.
    pub fn lent_room(self, room: u64) -> Lent {
        Lent {
            bytes: self.room_left(room) - self.without_lent().room_left(room),
            ..self.lent
        }
    }

    fn without_lent(self) -> Self {
        Self {
            lent: Lent::default(),
            ..self
        }
    }

    fn held_in_swap(self) -> u64 {
        self.covered.saturating_add(self.lent.bytes)
    }

    /// The bytes by which this reserve passes `room`, the RAM free below
    /// the warning threshold.
    pub fn short_of(self, room: u64) -> u64 {
        (self.outside).saturating_sub(room.saturating_add(self.held_in_swap()))
    }
}

/// Sample the memory `memory` read and the free space of the filesystems
/// that hold `paths`. New work leaves `reserve` free.
pub fn sample(
    paths: &[&Path],
    settings: &Overload,
    (memory, reserve): (&MemoryRead, Reserve),
    free_space: &FreeSpace,
) -> HostSample {
    let (outside_room, reserve_short) = match memory {
        MemoryRead::Read(reading) => (
            outside_room(reading, settings, reserve.outside),
            reserve_short(reading, settings, reserve),
        ),
        MemoryRead::Off | MemoryRead::Failed => (None, 0),
    };
    let (memory, memory_room, lent) = match memory {
        MemoryRead::Off => (MemoryState::Healthy, Some(u64::MAX), Lent::default()),
        MemoryRead::Failed => (
            MemoryState::Unavailable(MissingReading::Memory),
            None,
            Lent::default(),
        ),
        MemoryRead::Read(reading) => {
            let (state, room) = reading_memory(reading, settings, reserve);
            (state, room, lent_room(reading, settings, reserve))
        }
    };
    HostSample {
        memory,
        memory_room,
        disk: free_space.least(paths, settings),
        outside_room,
        reserve_short,
        lent,
    }
}

/// A reading of a machine with all its memory free, which a test daemon's
/// admission reads in place of the memory of the machine running it.
#[cfg(any(test, feature = "test-support"))]
pub fn ample_memory() -> load::MemoryReading {
    let memory = load::Memory {
        total: 1 << 50,
        available: 1 << 50,
    };
    load::MemoryReading {
        memory,
        swap: None,
        stall: None,
        swap_ins: None,
        work: None,
        pressure: load::MemoryPressure {
            critical: None,
            stalled: None,
            warning: false,
            safe: true,
        },
        native: None,
    }
}

/// The memory state and room of `reading`, which leaves `reserve` free.
fn reading_memory(
    reading: &load::MemoryReading,
    settings: &Overload,
    reserve: Reserve,
) -> (MemoryState, Option<u64>) {
    // Work that could not be read admits nothing, as a failed probe.
    if reading.work == Some(load::WorkMemory::Unread) {
        return (MemoryState::Unavailable(MissingReading::WorkMemory), None);
    }
    (
        memory_state(reading.pressure),
        Some(reading_room(reading, settings, reserve)),
    )
}

/// Stall that has yet to hold counts as critical here: it starts nothing,
/// though it stops nothing yet. Memory is healthy only once it is safe, the
/// rule restores wait for, so a quiet sample amid stall reopens nothing. A
/// warning counts too: the ten-second stall it reads can pass its level
/// before the one-minute average that safety reads rises.
fn memory_state(pressure: load::MemoryPressure) -> MemoryState {
    if pressure.past_stop() {
        MemoryState::Critical
    } else if pressure.safe && !pressure.warning {
        MemoryState::Healthy
    } else {
        MemoryState::Unhealthy
    }
}

/// The bytes new work may use under `reading`: the least that the
/// machine's memory, and the work's under its limit, leave below the
/// warning threshold, with `reserve` free. Swap on disk that holds its
/// covered bytes leaves them in the machine's RAM, but not under the
/// work's limit, which its swap counts toward. Memory outside the work
/// grows into the machine's RAM alone.
fn reading_room(reading: &load::MemoryReading, settings: &Overload, reserve: Reserve) -> u64 {
    let machine = kept(reading, reserve).room_left(memory_room(reading.memory, settings));
    let work = match reading.work {
        Some(load::WorkMemory::Read { memory, .. }) => Some(memory_room(memory, settings)),
        Some(load::WorkMemory::Unread) | None => None,
    };
    work.map_or(machine, |work| work.min(machine))
}

/// The bytes of the room under `reading` that `reserve`'s lent bytes add:
/// none where the work's limit binds, which the swap that holds them
/// counts toward.
fn lent_room(reading: &load::MemoryReading, settings: &Overload, reserve: Reserve) -> Lent {
    let with = reading_room(reading, settings, reserve);
    let without = reading_room(reading, settings, reserve.without_lent());
    Lent {
        bytes: with - without,
        ..reserve.lent
    }
}

/// The bytes by which `reserve` passes what the machine's RAM leaves below
/// the warning threshold under `reading`.
fn reserve_short(reading: &load::MemoryReading, settings: &Overload, reserve: Reserve) -> u64 {
    kept(reading, reserve).short_of(memory_room(reading.memory, settings))
}

/// `reserve` as `reading` keeps it, with the margin of memory outside
/// Shoal's work that [`outside_margin`] gives.
fn kept(reading: &load::MemoryReading, reserve: Reserve) -> Reserve {
    Reserve {
        outside: outside_margin(reading, reserve),
        ..reserve
    }
}

/// The margin of `reserve` that memory outside Shoal's work keeps under
/// `reading`: none without a reading of the work, where it holds what it
/// reads, as before its margin was learned.
fn outside_margin(reading: &load::MemoryReading, reserve: Reserve) -> u64 {
    reading.outside_work().map_or(0, |_| reserve.outside)
}

/// The bytes below the machine's warning threshold that memory outside
/// Shoal's work leaves under `reading`, where it grows by `margin`; none
/// without a reading of the work.
fn outside_room(reading: &load::MemoryReading, settings: &Overload, margin: u64) -> Option<u64> {
    let outside = reading.outside_work()?.saturating_add(margin);
    Some(below_warning(reading.memory.total, settings).saturating_sub(outside))
}

/// The bytes new work may use before `memory` in use reaches the warning
/// threshold.
fn memory_room(memory: load::Memory, settings: &Overload) -> u64 {
    let used = memory.total - memory.available;
    below_warning(memory.total, settings).saturating_sub(used)
}

/// The bytes of `total` below the warning threshold.
fn below_warning(total: u64, settings: &Overload) -> u64 {
    let warning = u128::from(total) * u128::from(settings.warning.memory_used_percent) / 100;
    warning.try_into().unwrap_or(u64::MAX)
}

/// Where admission reads each filesystem's free space: on the host, unless
/// a test fixed it to keep admission off the free space of the machine
/// running it.
#[derive(Default)]
pub struct FreeSpace {
    #[cfg(any(test, feature = "test-support"))]
    fixed: std::sync::OnceLock<u64>,
}

impl FreeSpace {
    /// Read `free` bytes as every filesystem's free space from now on.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fix(&self, free: u64) {
        self.fixed.get_or_init(|| free);
    }

    /// The filesystem with the least free space among those that hold
    /// `paths`, none with disk protection off.
    pub fn least(&self, paths: &[&Path], settings: &Overload) -> Option<DiskFree> {
        match settings.disk.enabled {
            true => least_free(paths, |path| self.available(path)),
            false => None,
        }
    }

    fn available(&self, path: &Path) -> std::io::Result<u64> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(free) = self.fixed.get() {
            return Ok(*free);
        }
        fsutil::disk_space::available_bytes(path)
    }
}

/// The filesystem with the least free space among those that hold `paths`.
/// A path whose read fails, such as a removed workspace's, holds nothing, as
/// `docs/design/queue.md` says.
fn least_free(
    paths: &[&Path],
    available: impl Fn(&Path) -> std::io::Result<u64>,
) -> Option<DiskFree> {
    (paths.iter())
        .filter_map(|path| {
            let free = available(path).ok()?;
            Some(DiskFree {
                path: path.to_path_buf(),
                free,
            })
        })
        .min_by_key(|disk| disk.free)
}

/// What the readings leave for one more agent's start beside `agents`.
/// Critical or unavailable memory and low disk hold it, but an idle machine,
/// where nothing runs or starts, starts one past the disk's warning. With
/// memory protection off, the stagger does not apply.
pub fn agent_room(sample: &HostSample, agents: Agents, settings: &Overload) -> AgentRoom {
    if let Some(held) = held_whatever_runs(sample, settings) {
        return AgentRoom::Held(held);
    }
    if settings.memory.enabled && agents.newest.is_some_and(|age| age < STAGGER) {
        return AgentRoom::Staggered;
    }
    if !disk_low(sample.disk.as_ref(), settings) {
        return AgentRoom::Open;
    }
    match agents.active + agents.jobs + agents.commands {
        0 => AgentRoom::OneOnly,
        _ => AgentRoom::Held(HeldBy::Disk),
    }
}

/// What measured memory and disk leave for a command or seed build beside
/// `agents`: it fits when its memory stays below what is left under the
/// warning threshold once every running build uses what it has yet to use.
/// The stagger does not hold it, since its reservation counts its whole
/// expected memory from its start. With no job, command or seed build running and memory healthy, one starts
/// whatever it is expected to use: the agents it runs beside free no memory
/// by its waiting, so it would wait for good. A pooled CI job the hub granted
/// this machine runs nothing yet, so it leaves that exception to itself, as
/// its bid took it. Low disk holds back every one, the first too. With memory
/// protection off, that exception does not apply.
pub fn measured_room(sample: &HostSample, agents: Agents, settings: &Overload) -> Room {
    if let Some(held) = held_whatever_runs(sample, settings) {
        return Room::Held(held);
    }
    if disk_low(sample.disk.as_ref(), settings) {
        return Room::Held(HeldBy::Disk);
    }
    if !settings.memory.enabled {
        return free_room(sample, agents);
    }
    let running = agents.jobs - agents.granted_jobs + agents.commands;
    if running == 0 && sample.memory == MemoryState::Healthy {
        return sample.idle();
    }
    free_room(sample, agents)
}

/// What measured memory leaves a new build once every job, command and
/// seed build uses what it is expected to. The lent bytes leave no deficit,
/// since the running builds keep them.
fn free_room(sample: &HostSample, agents: Agents) -> Room {
    let Some(room) = sample.memory_room else {
        return Room::Held(HeldBy::Reading {
            reading: MissingReading::Memory,
        });
    };
    let unestimated = agents.unestimated_build();
    if sample.memory != MemoryState::Healthy {
        return Room::Unhealthy { unestimated };
    }
    let reserved = agents.reserved_memory();
    let free = (room.saturating_sub(sample.lent.bytes)).saturating_add(sample.lent_to_new_builds());
    Room::Free {
        memory: free.saturating_sub(reserved),
        deficit: reserved.saturating_sub(room),
        unestimated,
    }
}

/// Whether the free space of `disk` holds back new starts: below the
/// warning threshold.
pub fn disk_low(disk: Option<&DiskFree>, settings: &Overload) -> bool {
    disk_state(disk, settings) != Disk::Healthy
}

/// Free disk space against the overload thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Disk {
    Healthy,
    /// Below the warning threshold: work waits beside running work.
    Low,
    /// Below the stop threshold: every start waits.
    Critical,
}

/// Where the free space of `disk` stands against the thresholds; an unread
/// disk holds nothing.
fn disk_state(disk: Option<&DiskFree>, settings: &Overload) -> Disk {
    match disk {
        Some(disk) if disk.free < settings.disk.stop_free_bytes() => Disk::Critical,
        Some(disk) if disk.free < settings.warning.disk_free_bytes() => Disk::Low,
        Some(_) | None => Disk::Healthy,
    }
}

/// What holds every start, an idle machine's too: memory
/// that is critical or unread, or disk below its stop threshold.
fn held_whatever_runs(sample: &HostSample, settings: &Overload) -> Option<HeldBy> {
    match (sample.memory, disk_state(sample.disk.as_ref(), settings)) {
        (MemoryState::Critical, _) => Some(HeldBy::Pressure),
        (MemoryState::Unavailable(reading), _) => Some(HeldBy::Reading { reading }),
        (_, Disk::Critical) => Some(HeldBy::Disk),
        (MemoryState::Healthy | MemoryState::Unhealthy, Disk::Healthy | Disk::Low) => None,
    }
}

mod cap;
mod hold;
#[cfg(test)]
mod tests;
