use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{space_names::SpaceSelector, time::UnixTime};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::Duration,
};

use anyhow::{Context, Result};
use shoal_daemon_base::containers::ContainerUsage;
use tokio::time::Instant;

use crate::{
    agent_peaks::AgentPeaks,
    log,
    model::WorkspaceUsage,
    process::{
        identity::{self, Identity},
        load::SampledWork,
        usage::{self, Reading},
    },
};

pub const SAMPLE_INTERVAL: Duration = Duration::from_secs(10);
pub const STALE: Duration = Duration::from_secs(30);
/// A sample's time is its processes' reading, taken before this wait, so it is
/// recorded up to one wait later, and the next one up to an interval and a wait
/// after that.
pub const CONTAINER_READ_LIMIT: Duration = Duration::from_secs(8);
const _: () = assert!(
    2 * CONTAINER_READ_LIMIT.as_secs() + SAMPLE_INTERVAL.as_secs() < STALE.as_secs(),
    "a runtime that always times out would let every sample go stale"
);

pub type ContainerReadings = Result<Vec<(SpaceId, Result<ContainerUsage>)>>;

mod containers;

pub use containers::ContainerReading;
use containers::Containers;

#[derive(Debug)]
pub enum MissedReading {
    Runtime(String),
    Workspace(SpaceId, String),
}

impl MissedReading {
    pub fn text(&self, shown: impl Fn(&SpaceId) -> SpaceSelector) -> String {
        match self {
            Self::Runtime(error) => format!("the container runtime ({error}); start it"),
            Self::Workspace(workspace, error) => {
                let workspace = shown(workspace);
                format!(
                    "the containers of workspace {workspace} ({error}); stop them with shoal release containers --space {workspace}"
                )
            }
        }
    }
}

pub struct Sample {
    pub time: Instant,
    /// Read once so that every read of the sample tells the same time.
    pub taken_at: UnixTime,
    pub programs: HashMap<SpaceId, BTreeMap<String, u32>>,
    pub processes: HashMap<Identity, (SpaceId, Reading)>,
    /// Processes that exited but whose parent has not reaped them, so their
    /// time has not reached it yet. They use no memory and are not counted.
    pub unreaped: HashSet<Identity>,
    pub in_work_slice: HashSet<Identity>,
    pub oneshots: Oneshots,
    /// Their processes and what they start count as the commands' memory.
    pub commands: HashSet<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Oneshots {
    pub memory_bytes: u64,
    pub work_slice_bytes: u64,
}

impl Oneshots {
    pub fn read(
        found: &[Identity],
        reading: impl Fn(u32) -> Result<Option<Reading>>,
        in_slice: impl Fn(u32) -> bool,
    ) -> Result<Self> {
        let mut oneshots = Self::default();
        for identity in found {
            let Some(reading) = reading(identity.pid)? else {
                continue;
            };
            oneshots.memory_bytes = oneshots.memory_bytes.saturating_add(reading.memory);
            if in_slice(identity.pid) {
                oneshots.work_slice_bytes =
                    oneshots.work_slice_bytes.saturating_add(reading.memory);
            }
        }
        Ok(oneshots)
    }
}

impl Sample {
    pub fn count_programs(&mut self, count: impl Fn(Vec<u32>) -> BTreeMap<String, u32>) {
        let mut pids: HashMap<SpaceId, Vec<u32>> = HashMap::new();
        for (identity, (workspace, _)) in &self.processes {
            if !self.unreaped.contains(identity) {
                pids.entry(workspace.clone())
                    .or_default()
                    .push(identity.pid);
            }
        }
        self.programs = (pids.into_iter())
            .map(|(workspace, pids)| (workspace, count(pids)))
            .collect();
    }

    pub fn mark_work_slice(&mut self, holds: impl Fn(u32) -> bool) {
        self.in_work_slice = (self.processes.keys())
            .filter(|identity| holds(identity.pid))
            .cloned()
            .collect();
    }

    fn in_work_slice_memory(&self) -> u64 {
        (self.in_work_slice.iter())
            .filter(|identity| !self.unreaped.contains(*identity))
            .filter_map(|identity| self.processes.get(identity))
            .fold(0, |total, (_, reading)| {
                total.saturating_add(reading.memory)
            })
    }
}

#[derive(Default)]
pub struct WorkspaceUsages {
    latest: Option<Sample>,
    usage: HashMap<SpaceId, WorkspaceUsage>,
    containers: Containers,
    /// Counted time of ended processes that their reaper's reaped time does not
    /// show yet, per live ancestor that may reap them. A parent read just
    /// before it reaped a child gone by its own read shows the child's time one
    /// sample later.
    pending: HashMap<Identity, Vec<Counted>>,
    unread_containers: HashSet<SpaceId>,
    /// Since when the container runtime has not answered.
    containers_unreadable: Option<Instant>,
    peaks: AgentPeaks,
}

impl WorkspaceUsages {
    /// A failed or late sample forgets the previous one, so no CPU use spans a
    /// gap in what was measured. The missed readings are returned while
    /// they leave the work's memory unknown.
    pub fn record(
        &mut self,
        sample: Result<Sample>,
        containers: ContainerReadings,
    ) -> Option<Vec<MissedReading>> {
        match sample {
            Ok(sample) => {
                let previous = self
                    .latest
                    .take()
                    .filter(|previous| sample.time.duration_since(previous.time) <= STALE);
                self.usage = usage(previous.as_ref(), &sample, &mut self.pending);
                let missed = self.read_containers(containers, sample.time);
                add_containers(
                    &mut self.usage,
                    &self.containers,
                    sample.time,
                    previous.is_some(),
                );
                self.peaks
                    .observe(agent_memory(&self.usage, &self.containers));
                let complete = self.containers.complete(sample.time);
                self.latest = Some(sample);
                (!complete).then_some(missed)
            }
            Err(error) => {
                // Log once per gap: a platform without readings would repeat
                // it forever.
                if self.latest.take().is_some() {
                    log!("workspace usage: {error:#}");
                }
                self.usage.clear();
                self.read_containers(containers, Instant::now());
                None
            }
        }
    }

    /// Logs each gap in the readings once, as it begins and as it ends.
    fn read_containers(&mut self, readings: ContainerReadings, at: Instant) -> Vec<MissedReading> {
        let missed = self.containers.follow(readings, at);
        let runtime = missed.iter().find_map(|missed| match missed {
            MissedReading::Runtime(error) => Some(error),
            MissedReading::Workspace(..) => None,
        });
        match (runtime, self.containers_unreadable) {
            (Some(error), None) => {
                log!("container usage: {error}");
                self.containers_unreadable = Some(at);
            }
            (None, Some(since)) => {
                let gap = at.duration_since(since).as_secs();
                log!("container usage: the runtime answered again after {gap} s");
                self.containers_unreadable = None;
            }
            (Some(_), Some(_)) | (None, None) => {}
        }
        if runtime.is_some() {
            return missed;
        }
        let unread: HashSet<SpaceId> = (missed.iter())
            .filter_map(|missed| match missed {
                MissedReading::Workspace(space, error) => Some((space, error)),
                MissedReading::Runtime(_) => None,
            })
            .map(|(space, error)| {
                if !self.unread_containers.contains(space) {
                    log!("container usage of {space}: {error}");
                }
                space.clone()
            })
            .collect();
        self.unread_containers = unread;
        missed
    }

    pub fn tracked(&self) -> Vec<(SpaceId, Identity)> {
        self.latest.as_ref().map_or_else(Vec::new, |latest| {
            latest
                .processes
                .iter()
                .map(|(identity, (workspace, _))| (workspace.clone(), identity.clone()))
                .collect()
        })
    }

    /// None while a space's containers have gone unread for longer than
    /// [`STALE`], since the sample then misses what they hold.
    pub fn memory(&self, now: Instant) -> Option<SampledWork> {
        let latest = self.latest.as_ref()?;
        if now.duration_since(latest.time) > STALE || !self.containers.complete(now) {
            return None;
        }
        let spaces = (self.usage.values()).fold(0u64, |total, usage| {
            total.saturating_add(usage.memory_bytes)
        });
        let all = spaces.saturating_add(latest.oneshots.memory_bytes);
        let in_slice =
            (latest.in_work_slice_memory()).saturating_add(latest.oneshots.work_slice_bytes);
        Some(SampledWork {
            all,
            outside_slice: all.saturating_sub(in_slice),
        })
    }

    pub fn rise_after_call(&mut self, space: &SpaceId, now: Instant) -> Option<u64> {
        self.peaks.rise_after_call(space, now)
    }

    /// What `id`'s containers hold: their latest read through a gap until it
    /// is [`STALE`]. None without containers or while they are unread.
    pub fn containers(&self, id: &SpaceId, now: Instant) -> Option<ContainerUsage> {
        self.fresh(now)?;
        self.containers.get(id)?.usable(now)
    }

    pub fn get(&self, id: &SpaceId, now: Instant) -> Option<WorkspaceUsage> {
        self.fresh(now)?;
        self.usage.get(id).cloned()
    }

    /// None unless the latest sample measured all of `id`, so that what
    /// learns from it never learns a gap in a reading as use.
    pub fn sampled(&self, id: &SpaceId, now: Instant) -> Option<Sampled> {
        let latest = self.fresh(now)?;
        if !self.containers.measured(id) {
            return None;
        }
        Some(Sampled {
            usage: self.usage.get(id)?.clone(),
            programs: latest.programs.get(id).cloned().unwrap_or_default(),
            taken_at: latest.taken_at,
        })
    }

    fn fresh(&self, now: Instant) -> Option<&Sample> {
        let latest = self.latest.as_ref()?;
        (now.duration_since(latest.time) <= STALE).then_some(latest)
    }
}

pub struct Sampled {
    pub usage: WorkspaceUsage,
    pub programs: BTreeMap<String, u32>,
    pub taken_at: UnixTime,
}

pub struct WorkspaceSample {
    pub usage: WorkspaceUsage,
    pub programs: BTreeMap<String, u32>,
    pub sampled_at: UnixTime,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Counted {
    pub nanoseconds: u64,
    /// A process that reaches the ancestor only through parents that ended too
    /// may have been orphaned to init instead.
    pub direct: bool,
    pub carried: bool,
}

/// A process gone since counted its time already, and its nearest ancestor
/// still in its workspace may have reaped it: what that ancestor's reaped time
/// shows of it is not counted again, and what it does not show yet stays
/// `pending` for one sample.
pub fn usage(
    previous: Option<&Sample>,
    current: &Sample,
    pending: &mut HashMap<Identity, Vec<Counted>>,
) -> HashMap<SpaceId, WorkspaceUsage> {
    let mut usage: HashMap<SpaceId, WorkspaceUsage> = HashMap::new();
    let mut used: HashMap<&SpaceId, u64> = HashMap::new();
    let commands = command_processes(current);
    for (identity, (workspace, reading)) in &current.processes {
        let entry = usage.entry(workspace.clone()).or_default();
        if !current.unreaped.contains(identity) {
            entry.processes += 1;
            entry.memory_bytes = entry.memory_bytes.saturating_add(reading.memory);
            if commands.contains(&identity.pid) {
                entry.command_memory_bytes =
                    entry.command_memory_bytes.saturating_add(reading.memory);
            }
        }
        let before = previous
            .and_then(|previous| previous.processes.get(identity))
            .map_or(0, |(_, before)| before.total());
        *used.entry(workspace).or_default() += reading.total().saturating_sub(before);
    }
    let Some(previous) = previous else {
        pending.clear();
        return usage;
    };
    let mut owed = routed_to_reapers(previous, current, pending);
    for (identity, counted) in pending.drain() {
        if current.processes.contains_key(&identity) {
            owed.entry(identity).or_default().extend(counted);
        }
    }
    for (identity, counted) in owed {
        let Some((workspace, reading)) = current.processes.get(&identity) else {
            continue;
        };
        let before = previous
            .processes
            .get(&identity)
            .map_or(0, |(_, before)| before.reaped);
        let (shown, waiting) = reconcile(reading.reaped.saturating_sub(before), counted);
        if let Some(used) = used.get_mut(workspace) {
            *used = used.saturating_sub(shown);
        }
        if !waiting.is_empty() {
            pending.insert(identity, waiting);
        }
    }
    let elapsed = current.time.duration_since(previous.time).as_nanos() as f64;
    for (workspace, entry) in &mut usage {
        let used = used.get(workspace).copied().unwrap_or_default();
        entry.cpu_percent = (elapsed > 0.0).then(|| used as f64 * 100.0 / elapsed);
    }
    usage
}

fn command_processes(current: &Sample) -> HashSet<u32> {
    let parents: HashMap<u32, (&SpaceId, u32)> = (current.processes.iter())
        .map(|(identity, (space, reading))| (identity.pid, (space, reading.parent)))
        .collect();
    let mut below = HashSet::new();
    for (&pid, &(space, _)) in &parents {
        // Each step reaches another process, unless a reused PID makes a cycle.
        let mut at = pid;
        for _ in 0..=parents.len() {
            let Some(&(_, parent)) = parents.get(&at).filter(|(owner, _)| *owner == space) else {
                break;
            };
            if current.commands.contains(&at) {
                below.insert(pid);
                break;
            }
            at = parent;
        }
    }
    below
}

/// A space whose containers went unread counts its processes alone, so
/// protection still ranks it, and its CPU use is unknown. One whose reading is
/// stale counts the containers' latest memory, and its CPU use is unknown too.
fn add_containers(
    usage: &mut HashMap<SpaceId, WorkspaceUsage>,
    containers: &Containers,
    at: Instant,
    measured: bool,
) {
    for (workspace, reading) in containers.iter() {
        let Some(read) = reading.usable(at) else {
            if let Some(processes) = usage.get_mut(workspace) {
                processes.cpu_percent = None;
            }
            continue;
        };
        let entry = usage.entry(workspace.clone()).or_default();
        entry.memory_bytes = entry.memory_bytes.saturating_add(read.memory_bytes);
        entry.cpu_percent = match reading {
            ContainerReading::Measured { .. } if measured => {
                Some(entry.cpu_percent.unwrap_or(0.0) + read.cpu_percent)
            }
            ContainerReading::Measured { .. } => entry.cpu_percent,
            ContainerReading::Stale { .. } | ContainerReading::Unread => None,
        };
    }
}

/// What each present space's agent holds, `None` where its containers went
/// unread. A space whose containers have no usable reading and which runs no
/// processes has no usage, but is present all the same.
fn agent_memory(
    usage: &HashMap<SpaceId, WorkspaceUsage>,
    containers: &Containers,
) -> HashMap<SpaceId, Option<u64>> {
    let present = usage.keys().chain(containers.iter().map(|(id, _)| id));
    present
        .map(|id| {
            let measured = usage.get(id).filter(|_| containers.measured(id));
            (id.clone(), measured.map(WorkspaceUsage::agent_memory_bytes))
        })
        .collect()
}

/// A direct child is certainly in the reaped time, as far as it reaches. A
/// deeper descendant is in it only when it fits whole in what the direct
/// children leave; otherwise its ended parent did not reap it.
pub fn reconcile(reaped: u64, mut counted: Vec<Counted>) -> (u64, Vec<Counted>) {
    counted.sort_by_key(|counted| !counted.direct);
    let mut left = reaped;
    let mut waiting = Vec::new();
    for counted in counted {
        let shown = if counted.direct || counted.nanoseconds <= left {
            counted.nanoseconds.min(left)
        } else {
            0
        };
        left -= shown;
        if shown < counted.nanoseconds && !counted.carried {
            waiting.push(Counted {
                nanoseconds: counted.nanoseconds - shown,
                carried: true,
                ..counted
            });
        }
    }
    (reaped - left, waiting)
}

fn routed_to_reapers(
    previous: &Sample,
    current: &Sample,
    pending: &HashMap<Identity, Vec<Counted>>,
) -> HashMap<Identity, Vec<Counted>> {
    let live: HashMap<(&SpaceId, u32), &Identity> = current
        .processes
        .iter()
        .map(|(identity, (workspace, _))| ((workspace, identity.pid), identity))
        .collect();
    let ended: HashMap<(&SpaceId, u32), u32> = previous
        .processes
        .iter()
        .filter(|(identity, _)| !current.processes.contains_key(identity))
        .map(|(identity, (workspace, reading))| ((workspace, identity.pid), reading.parent))
        .collect();
    let mut routed: HashMap<Identity, Vec<Counted>> = HashMap::new();
    for (identity, (workspace, reading)) in &previous.processes {
        if !ended.contains_key(&(workspace, identity.pid)) {
            continue;
        }
        let Some((reaper, direct)) = reaper(&live, &ended, workspace, reading.parent) else {
            continue;
        };
        let counted = routed.entry(reaper.clone()).or_default();
        counted.push(Counted {
            nanoseconds: reading.total(),
            direct,
            carried: false,
        });
        counted.extend(
            pending
                .get(identity)
                .into_iter()
                .flatten()
                .map(|awaited| Counted {
                    direct: false,
                    ..*awaited
                }),
        );
    }
    routed
}

fn reaper<'a>(
    live: &HashMap<(&SpaceId, u32), &'a Identity>,
    ended: &HashMap<(&SpaceId, u32), u32>,
    workspace: &SpaceId,
    mut parent: u32,
) -> Option<(&'a Identity, bool)> {
    // Each step reaches another ended process, unless a reused PID makes a
    // cycle.
    for step in 0..=ended.len() {
        if let Some(identity) = live.get(&(workspace, parent)) {
            return Some((identity, step == 0));
        }
        parent = *ended.get(&(workspace, parent))?;
    }
    None
}

pub async fn sample(
    store: &crate::Store,
    inventories: &identity::Inventories,
    tracked: Vec<(SpaceId, Identity)>,
    oneshot_runs: HashSet<String>,
) -> Result<Sample> {
    let (ids, commands) = store
        .read(|db| {
            let ids = shoal_store::spaces::ids(db.state()).into_iter().collect();
            Ok((ids, command_pids(db.state())?))
        })
        .await?;
    let running = inventories.scan_workspaces(ids).await?;
    let oneshots = inventories.scan_oneshot_runs(oneshot_runs).await?;
    let found: HashSet<&Identity> = running.iter().map(|(_, identity)| identity).collect();
    let missed: Vec<_> = tracked
        .into_iter()
        .filter(|(_, identity)| !found.contains(identity))
        .collect();
    let reading = move || {
        let mut sample = read(running, missed, usage::read, state)?;
        sample.commands = commands;
        let holds = crate::process::work_slice::holds;
        sample.mark_work_slice(holds);
        sample.oneshots = Oneshots::read(&oneshots, usage::read, holds)?;
        sample.count_programs(shoal_core::process::programs::programs);
        Ok(sample)
    };
    tokio::task::spawn_blocking(reading)
        .await
        .context("workspace usage worker failed")?
}

pub enum State {
    Running,
    Unreaped,
    Gone,
}

pub fn state(identity: &Identity) -> Result<State> {
    Ok(if identity::alive(identity)? {
        State::Running
    } else if identity::unreaped(identity)? {
        State::Unreaped
    } else {
        State::Gone
    })
}

/// A child reaped after its own reading may show in its parent's, so it counts
/// as gone and its time as its reaper's. A missed process counts only while
/// unreaped, since one still running no longer carries the identity.
pub fn read(
    found: Vec<(SpaceId, Identity)>,
    missed: Vec<(SpaceId, Identity)>,
    reading: impl Fn(u32) -> Result<Option<Reading>>,
    state: impl Fn(&Identity) -> Result<State>,
) -> Result<Sample> {
    let candidates = found
        .into_iter()
        .map(|candidate| (candidate, true))
        .chain(missed.into_iter().map(|candidate| (candidate, false)));
    let mut readings = Vec::new();
    for ((workspace, identity), scanned) in candidates {
        if let Some(reading) = reading(identity.pid)? {
            readings.push((workspace, identity, scanned, reading));
        }
    }
    let mut processes = HashMap::new();
    let mut unreaped = HashSet::new();
    for (workspace, identity, scanned, reading) in readings {
        match state(&identity)? {
            State::Running if scanned => {}
            State::Unreaped => {
                unreaped.insert(identity.clone());
            }
            State::Running | State::Gone => continue,
        }
        processes.insert(identity, (workspace, reading));
    }
    Ok(Sample {
        time: Instant::now(),
        taken_at: UnixTime::now(),
        programs: HashMap::new(),
        processes,
        unreaped,
        in_work_slice: HashSet::new(),
        oneshots: Oneshots::default(),
        commands: HashSet::new(),
    })
}

fn command_pids(state: &shoal_store::State) -> Result<HashSet<u32>> {
    Ok((shoal_store::all_executions(state)?.into_iter())
        .filter(|execution| execution.agent.is_none())
        .filter_map(|execution| Some(execution.child?.pid))
        .collect())
}
