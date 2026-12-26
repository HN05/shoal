use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use crate::config::overload::Overload;
use crate::model::{HeldBy, MissingReading};
use crate::{memory_pressure, process::load};
use shoal_core::host_readings::HostReadings;
pub use shoal_protocol::executions::STAGGER;
use shoal_schedule::pressure::Assessment;

pub use cap::MachineCap;
pub use hold::machine_hold;

pub const SETTLES_IN: Duration = Duration::from_secs(3 * 60);
const ASSUMED_BUILD_MEMORY: u64 = 2 << 30;
const MIN_UNESTIMATED_BUILD_MEMORY: u64 = 1 << 30;

#[derive(Debug, Clone, PartialEq)]
pub struct HostSample {
    pub memory: MemoryState,
    pub memory_room: Option<u64>,
    pub disk: Option<DiskFree>,
    /// Below the warning threshold, at the memory's reading plus its margin.
    /// `None` without a reading of the work.
    pub outside_room: Option<u64>,
    /// By how much the reserve passes what the machine's RAM leaves, which
    /// `memory_room` counts as none.
    pub reserve_short: u64,
    /// The part of `memory_room` that the running builds keep: swap on disk
    /// leaves it in RAM by holding what they have yet to use.
    pub lent: Lent,
    /// A start shows in the reading only later, so the next one waits. Never
    /// with memory protection off.
    pub paced: bool,
}

/// What swap on disk holds of what the running jobs, commands and seed builds
/// have yet to use of their central predictions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Lent {
    pub bytes: u64,
    pub to_new_builds: bool,
}

impl HostSample {
    fn lent_to_new_builds(&self) -> u64 {
        match self.lent.to_new_builds {
            true => self.lent.bytes,
            false => 0,
        }
    }

    fn idle(&self) -> Room {
        Room::Idle {
            beside: self.outside_room,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskFree {
    pub path: PathBuf,
    pub free: u64,
}

pub use shoal_daemon_base::jobs::JobCost;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryState {
    Healthy,
    /// Also until memory is back below every recovery level. Builds wait,
    /// agents start.
    Unhealthy,
    Critical,
    Unavailable(MissingReading),
}

/// An agent's memory counts only as the machine's reading holds it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Agents {
    pub total: u32,
    pub active: u32,
    pub jobs: u32,
    pub granted_jobs: u32,
    /// The agents that ran for at least [`SETTLES_IN`], at the latest sample.
    pub settled_memory: u64,
    pub measured: u32,
    /// What each job is expected to use beyond what its workspace holds now,
    /// less what its margin has left.
    pub job_reservation: u64,
    pub commands: u32,
    /// What each command and seed build is expected to use beyond what it holds
    /// now, less what its margin has left.
    pub command_reservation: u64,
    pub margin_reserve: u64,
    pub newest: Option<Duration>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "a machine runs a few jobs at once"
)]
pub enum Activity {
    Starting(Duration),
    Pooled,
    Running {
        age: Duration,
        memory: Option<u64>,
    },
    Stopped,
    /// It counts as a job, but the target set claims its memory in its band
    /// rather than reserving it, so running work makes room for it, and it
    /// staggers nothing.
    GrantedJob,
    /// `memory` counts as its peaks do. `outlasting` is the part whose RAM its
    /// end does not free: its swap and active page cache. Each is `None` where
    /// it cannot be read.
    Job {
        age: Duration,
        cost: JobCost,
        memory: Option<u64>,
        outlasting: Option<u64>,
    },
    /// `margin` is the part of `expected` for how far its predictions miss. The
    /// reservation counts the whole expected memory from the start, so it
    /// staggers no start.
    Measured {
        expected: Option<u64>,
        margin: u64,
        using: u64,
    },
    /// The reading holds its memory in RAM. It reserves nothing and counts as
    /// no running command, so the first command, its resume among them, may
    /// start beside it.
    Paused,
}

/// `free` is what the running work leaves below the warning threshold once it
/// uses what it is expected to. Only new builds may claim the lent bytes.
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

/// `None` where readings or disk hold every start, or past a memory warning,
/// which no displacement may get around.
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

/// An agent's start waits for no memory: its own counts once the reading holds
/// it.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentRoom {
    Staggered,
    Held(HeldBy),
    OneOnly,
    Open,
}

impl AgentRoom {
    pub fn fits(&self) -> Result<(), Unfit> {
        match self {
            Self::Staggered => Err(Unfit::Staggered),
            Self::Held(held) => Err(Unfit::Held(held.clone())),
            Self::OneOnly | Self::Open => Ok(()),
        }
    }

    pub fn after_start(self) -> Self {
        match self {
            Self::OneOnly => Self::Staggered,
            room => room,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Room {
    Staggered,
    Held(HeldBy),
    /// Holds builds until memory recovers, even with a reservation.
    Unhealthy {
        unestimated: u64,
    },
    /// With no build running, one starts whatever Shoal's work holds, where it
    /// fits in what memory outside the work leaves, `beside`, `None` where that
    /// is unknown.
    Idle {
        beside: Option<u64>,
    },
    Free {
        memory: u64,
        deficit: u64,
        unestimated: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cpu {
    pub busy: Option<f64>,
    pub level: u8,
}

impl Cpu {
    pub fn has_idle_cores(self) -> bool {
        self.busy.is_some_and(|busy| busy < f64::from(self.level))
    }

    /// The first job fits whatever the CPU reads, so agents' load never starves
    /// jobs.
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

#[derive(Debug, Clone, PartialEq)]
pub enum Unfit {
    Staggered,
    Held(HeldBy),
}

impl Unfit {
    /// The stagger is too brief to report.
    pub fn reported(self) -> Option<HeldBy> {
        match self {
            Self::Staggered => None,
            Self::Held(held) => Some(held),
        }
    }
}

impl Room {
    pub fn fits_job(&self, cost: JobCost) -> Result<(), Unfit> {
        self.fits(cost.memory())
    }

    pub fn fits_without_more_memory(&self) -> Result<(), Unfit> {
        match self {
            Self::Free { .. } => Ok(()),
            _ => self.fits(None),
        }
    }

    pub fn fits_measured(&self, expected: Option<u64>) -> Result<(), Unfit> {
        self.fits(expected)
    }

    /// An idle machine's start leaves memory outside Shoal's work no more room
    /// than any other. The margin gives way where only the central prediction
    /// fits: the bytes it may use then come back.
    pub fn fits_beside_outside(&self, footprint: Option<Footprint>) -> Result<Option<u64>, Unfit> {
        match (self, footprint) {
            (Self::Idle { beside: Some(left) }, Some(footprint)) => footprint.beside(*left),
            _ => Ok(None),
        }
    }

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

    fn fits(&self, memory: Option<u64>) -> Result<(), Unfit> {
        let (left, unestimated) = match *self {
            Self::Staggered => return Err(Unfit::Staggered),
            Self::Held(ref held) => return Err(Unfit::Held(held.clone())),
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
            false => Err(Unfit::Held(HeldBy::Memory {
                needed,
                left,
                whole_machine: false,
            })),
        }
    }
}

/// `central` is what the footprint shrinks to when its margin gives way.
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

    fn beside(self, left: u64) -> Result<Option<u64>, Unfit> {
        if self.whole <= left {
            return Ok(None);
        }
        if self.central <= left {
            return Ok(Some(left));
        }
        Err(Unfit::Held(HeldBy::Memory {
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

    pub fn settled_average(&self) -> Option<u64> {
        self.settled_memory.checked_div(u64::from(self.measured))
    }

    pub fn unestimated_build(&self) -> u64 {
        (self.settled_average()).map_or(ASSUMED_BUILD_MEMORY, |average| {
            average.max(MIN_UNESTIMATED_BUILD_MEMORY)
        })
    }

    pub fn central_reservation(&self) -> u64 {
        self.job_reservation
            .saturating_add(self.command_reservation)
    }

    fn reserved_memory(&self) -> u64 {
        (self.central_reservation()).saturating_add(self.margin_reserve)
    }
}

/// A build uses its margin last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct YetToUse {
    central: u64,
    margin: u64,
}

impl YetToUse {
    fn of(expected: u64, margin: u64, using: u64) -> Self {
        let margin = unused_margin(expected, margin, using);
        Self {
            central: expected.saturating_sub(using) - margin,
            margin,
        }
    }
}

fn job_yet_to_use(activity: Activity, unestimated: u64) -> Option<YetToUse> {
    let Activity::Job { cost, memory, .. } = activity else {
        return None;
    };
    let margin = cost.estimate.and_then(|estimate| estimate.margin);
    let margin = margin.map_or(0, |margin| margin.memory);
    let expected = cost.memory().unwrap_or(unestimated);
    Some(YetToUse::of(expected, margin, memory.unwrap_or(0)))
}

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

/// Each margin covers nine in ten of its own key's misses, and the sum of the
/// margins would reserve for every build missing at once.
pub fn pooled_margin(margins: impl IntoIterator<Item = u64>) -> u64 {
    PooledMargins::of(margins).pool()
}

/// Keeps the sum of the squares, so builds leave in any order as they end.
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

pub fn added_to_pool(pool: u64, margin: u64) -> u64 {
    pooled_margin([pool, margin]).saturating_sub(pool)
}

pub fn unused_margin(expected: u64, margin: u64, using: u64) -> u64 {
    margin.min(expected.saturating_sub(using))
}

#[derive(Debug)]
pub enum MemoryRead {
    Off,
    Failed,
    Read(Box<load::MemoryReading>),
}

pub fn read_memory(
    settings: &Overload,
    host: &HostReadings,
    work: Option<load::WorkLimit>,
    set_aside: u64,
    judged: Option<&Assessment>,
) -> MemoryRead {
    if !settings.memory.enabled {
        return MemoryRead::Off;
    }
    match host.memory(&settings.memory_levels(), work, set_aside) {
        Ok(reading) => MemoryRead::Read(Box::new(memory_pressure::heeding(
            reading, judged, settings,
        ))),
        Err(_) => MemoryRead::Failed,
    }
}

impl MemoryRead {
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reserve {
    /// Free swap on disk holds these bytes of the running work's margins, so
    /// the machine's RAM leaves them for new work.
    pub covered: u64,
    /// Free swap on disk holds these bytes of what the running builds have yet
    /// to use, so the machine's RAM leaves them to those builds.
    pub lent: Lent,
    pub outside: u64,
}

impl Reserve {
    pub fn room_left(self, room: u64) -> u64 {
        room.saturating_add(self.held_in_swap())
            .saturating_sub(self.outside)
    }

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

    pub fn short_of(self, room: u64) -> u64 {
        (self.outside).saturating_sub(room.saturating_add(self.held_in_swap()))
    }
}

pub fn sample(
    paths: &[&Path],
    settings: &Overload,
    (memory, reserve): (&MemoryRead, Reserve),
    host: &HostReadings,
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
        disk: least_disk(host, paths, settings),
        outside_room,
        reserve_short,
        lent,
        paced: settings.memory.enabled && host.lags_behind_starts(),
    }
}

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

/// Stall that has yet to hold starts nothing, though it stops nothing yet. A
/// warning counts too: the ten-second stall it reads can pass its level before
/// the one-minute average that safety reads rises.
fn memory_state(pressure: load::MemoryPressure) -> MemoryState {
    if pressure.past_stop() {
        MemoryState::Critical
    } else if pressure.safe && !pressure.warning {
        MemoryState::Healthy
    } else {
        MemoryState::Unhealthy
    }
}

/// The least that the machine's memory, and the work's under its limit, leave
/// below the warning threshold. Swap on disk that holds its covered bytes
/// leaves them in the machine's RAM, but not under the work's limit, which its
/// swap counts toward. Memory outside the work grows into the machine's RAM
/// alone.
fn reading_room(reading: &load::MemoryReading, settings: &Overload, reserve: Reserve) -> u64 {
    let machine = kept(reading, reserve).room_left(memory_room(reading.memory, settings));
    let work = match reading.work {
        Some(load::WorkMemory::Read { memory, .. }) => Some(memory_room(memory, settings)),
        Some(load::WorkMemory::Unread) | None => None,
    };
    work.map_or(machine, |work| work.min(machine))
}

/// None where the work's limit binds, which the swap that holds the lent bytes
/// counts toward.
fn lent_room(reading: &load::MemoryReading, settings: &Overload, reserve: Reserve) -> Lent {
    let with = reading_room(reading, settings, reserve);
    let without = reading_room(reading, settings, reserve.without_lent());
    Lent {
        bytes: with - without,
        ..reserve.lent
    }
}

fn reserve_short(reading: &load::MemoryReading, settings: &Overload, reserve: Reserve) -> u64 {
    kept(reading, reserve).short_of(memory_room(reading.memory, settings))
}

fn kept(reading: &load::MemoryReading, reserve: Reserve) -> Reserve {
    Reserve {
        outside: outside_margin(reading, reserve),
        ..reserve
    }
}

fn outside_margin(reading: &load::MemoryReading, reserve: Reserve) -> u64 {
    reading.outside_work().map_or(0, |_| reserve.outside)
}

fn outside_room(reading: &load::MemoryReading, settings: &Overload, margin: u64) -> Option<u64> {
    let outside = reading.outside_work()?.saturating_add(margin);
    Some(below_warning(reading.memory.total, settings).saturating_sub(outside))
}

fn memory_room(memory: load::Memory, settings: &Overload) -> u64 {
    let used = memory.total - memory.available;
    below_warning(memory.total, settings).saturating_sub(used)
}

fn below_warning(total: u64, settings: &Overload) -> u64 {
    let warning = u128::from(total) * u128::from(settings.warning.memory_used_percent) / 100;
    warning.try_into().unwrap_or(u64::MAX)
}

pub fn least_disk(host: &HostReadings, paths: &[&Path], settings: &Overload) -> Option<DiskFree> {
    match settings.disk.enabled {
        true => least_free(paths, |path| host.available_bytes(path)),
        false => None,
    }
}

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

/// An idle machine starts one agent past the disk's warning.
pub fn agent_room(sample: &HostSample, agents: Agents, settings: &Overload) -> AgentRoom {
    if let Some(held) = held_whatever_runs(sample, settings) {
        return AgentRoom::Held(held);
    }
    if sample.paced && agents.newest.is_some_and(|age| age < STAGGER) {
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

/// The stagger does not hold a build, since its reservation counts its whole
/// expected memory from its start. With no build running, one starts whatever
/// it is expected to use: the agents it runs beside free no memory by its
/// waiting.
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

pub fn disk_low(disk: Option<&DiskFree>, settings: &Overload) -> bool {
    disk_state(disk, settings) != Disk::Healthy
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Disk {
    Healthy,
    Low,
    Critical,
}

fn disk_state(disk: Option<&DiskFree>, settings: &Overload) -> Disk {
    match disk {
        Some(disk) if disk.free < settings.disk.stop_free_bytes() => Disk::Critical,
        Some(disk) if disk.free < settings.warning.disk_free_bytes() => Disk::Low,
        Some(_) | None => Disk::Healthy,
    }
}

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
