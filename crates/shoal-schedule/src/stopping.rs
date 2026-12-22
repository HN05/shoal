//! The order Shoal stops running work in to free resources.
//! `docs/design/protection.md` gives the order and why.
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use shoal_ids::{execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_time::UnixTime;

use shoal_protocol::{
    priority::Priority,
    rank::{Band, Tier},
};

/// The running work a stop may free resources from.
#[derive(Debug, Default)]
pub struct Running {
    pub jobs: Vec<RunningJob>,
    pub runs: Vec<RunningRun>,
    pub demos: Vec<RunningDemo>,
    pub agents: Vec<RunningAgent>,
    pub parents: HashMap<SpaceId, SpaceId>,
    /// The spaces whose agent may run out of the daemon's reach, such as
    /// one whose wrapper has yet to reconnect. No agent above one is in the
    /// order, since that agent cannot stop first.
    pub unreachable: HashSet<SpaceId>,
}

/// A CI job running in a workspace of its own.
#[derive(Debug)]
pub struct RunningJob {
    pub space: SpaceId,
    pub started: UnixTime,
}

/// A running `shoal run` command or seed build, which protection stops
/// through its admission.
#[derive(Debug)]
pub struct RunningRun {
    /// The queue ID it waited under.
    pub id: QueueEntryId,
    /// None for a seed build.
    pub space: Option<SpaceId>,
    pub running_for: Duration,
    /// Whether higher-ranked work paused it, so a stop loses less of it.
    pub paused: bool,
}

#[derive(Debug)]
pub struct RunningDemo {
    pub execution: ExecutionId,
    pub space: SpaceId,
    pub started: UnixTime,
}

#[derive(Debug)]
pub struct RunningAgent {
    pub execution: ExecutionId,
    pub space: SpaceId,
    pub light: bool,
    /// A duration rather than a start time, so that of agents started in
    /// one second the newest still goes first.
    pub running_for: Duration,
    pub interacted_at: Option<UnixTime>,
    /// When it went idle, while it is between turns.
    pub idle_since: Option<UnixTime>,
    /// Its own memory, without its space's commands, at its space's latest
    /// usage sample; none before one.
    pub memory_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Stop {
    /// The space whose work it stops; none for a seed build.
    pub space: Option<SpaceId>,
    pub work: Work,
    /// The band its work ranks in; none for a CI job, which stops last
    /// whatever its band.
    pub band: Option<Band>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Work {
    /// The CI job of the stop's workspace.
    Job,
    /// The `shoal run` command or seed build that waited under this ID.
    Run(QueueEntryId),
    Demo(ExecutionId),
    Agent {
        execution: ExecutionId,
        light: bool,
    },
}

impl Stop {
    pub fn agent(&self) -> Option<&ExecutionId> {
        match &self.work {
            Work::Agent { execution, .. } => Some(execution),
            Work::Job | Work::Run(_) | Work::Demo(_) => None,
        }
    }
}

/// The running work in the order it stops, first first.
#[derive(Debug, Default)]
pub struct StopOrder {
    stops: Vec<Stop>,
    parents: HashMap<SpaceId, SpaceId>,
}

/// A space of running work with the rank the queue gives its agent.
#[derive(Debug, Clone)]
pub struct RankedSpace {
    pub space: SpaceId,
    pub priority: Priority,
    pub tier: Tier,
}

impl StopOrder {
    /// `running` in stop order. `ranked` orders the spaces of its commands,
    /// demos and agents, first to start first; a space it leaves out ranks
    /// last.
    pub fn new(running: &Running, ranked: &[RankedSpace]) -> Self {
        let mut jobs: Vec<&RunningJob> = running.jobs.iter().collect();
        jobs.sort_by_key(|job| std::cmp::Reverse(job.started));
        let jobs = jobs.into_iter().map(|job| Stop {
            space: Some(job.space.clone()),
            work: Work::Job,
            band: None,
        });
        let ranks = Ranks::new(ranked);
        let memory = MemoryBelow::new(running);
        let held = lowest_rank_first(running, &ranks, &memory).into_iter();
        Self {
            stops: held.map(|work| work.stop(&ranks)).chain(jobs).collect(),
            parents: running.parents.clone(),
        }
    }

    pub fn stops(&self) -> &[Stop] {
        &self.stops
    }

    /// What stopping `stop` stops, in order: for an agent, every running
    /// agent below its space, leaves first, then the agent itself.
    pub fn with_agents_below<'a>(&'a self, stop: &'a Stop) -> Vec<&'a Stop> {
        let mut stops: Vec<&Stop> = match (&stop.work, &stop.space) {
            (Work::Agent { .. }, Some(space)) => (self.stops.iter())
                .filter(|other| other.agent().is_some())
                .filter(|other| {
                    other
                        .space
                        .as_ref()
                        .is_some_and(|below| self.is_below(below, space))
                })
                .collect(),
            _ => Vec::new(),
        };
        stops.push(stop);
        stops
    }

    pub fn is_below(&self, space: &SpaceId, ancestor: &SpaceId) -> bool {
        ancestors(&self.parents, space).any(|above| above == ancestor)
    }
}

/// The spaces above `space`, nearest first; a cycle ends the walk.
fn ancestors<'a>(
    parents: &'a HashMap<SpaceId, SpaceId>,
    space: &'a SpaceId,
) -> impl Iterator<Item = &'a SpaceId> {
    let mut seen = HashSet::from([space]);
    std::iter::successors(parents.get(space), move |above| parents.get(*above))
        .take_while(move |above| seen.insert(*above))
}

/// Each ranked space's rank and its place in the start order.
struct Ranks<'a>(HashMap<&'a SpaceId, (Band, usize)>);

impl<'a> Ranks<'a> {
    fn new(ranked: &'a [RankedSpace]) -> Self {
        Self(
            (ranked.iter().enumerate())
                .map(|(place, ranked)| {
                    let band = Band::Ranked {
                        priority: ranked.priority,
                        tier: ranked.tier,
                    };
                    (&ranked.space, (band, place))
                })
                .collect(),
        )
    }

    /// The band and place of `space`; one left out ranks and places last.
    fn of(&self, space: &SpaceId) -> (Band, usize) {
        (self.0.get(space).copied()).unwrap_or((Band::Unranked, usize::MAX))
    }
}

/// What stopping each space's agents frees of memory: the space's reading
/// with those of the spaces of the running agents below it, since their
/// agents stop first. A space none of them has a reading for is left out.
struct MemoryBelow<'a>(HashMap<&'a SpaceId, u64>);

impl<'a> MemoryBelow<'a> {
    fn new(running: &'a Running) -> Self {
        let mut readings: HashMap<&SpaceId, u64> = HashMap::new();
        for agent in &running.agents {
            if let Some(bytes) = agent.memory_bytes {
                readings.entry(&agent.space).or_insert(bytes);
            }
        }
        let mut totals: HashMap<&SpaceId, u64> = HashMap::new();
        for (space, bytes) in readings {
            let counted = std::iter::once(space).chain(ancestors(&running.parents, space));
            for counted in counted {
                *totals.entry(counted).or_default() += bytes;
            }
        }
        Self(totals)
    }

    fn of(&self, space: &SpaceId) -> Option<u64> {
        self.0.get(space).copied()
    }
}

/// What a stop of running work loses, least first, among work of one rank.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Loss {
    /// An idle agent loses no turn.
    IdleAgent,
    /// A paused command, whose memory is mostly in swap already.
    PausedCommand,
    /// A command runs again once it fits.
    Command,
    /// A demo's command runs again at once.
    Demo,
    WorkingAgent,
}

/// Running work that ranks with the queue, which every kind but a CI job
/// does.
#[derive(Clone, Copy)]
enum Held<'a> {
    Run(&'a RunningRun),
    Demo(&'a RunningDemo),
    Agent(&'a RunningAgent),
}

impl<'a> Held<'a> {
    fn agent(&self) -> Option<&'a RunningAgent> {
        match self {
            Self::Agent(agent) => Some(agent),
            Self::Run(_) | Self::Demo(_) => None,
        }
    }
}

impl Held<'_> {
    fn stop(self, ranks: &Ranks) -> Stop {
        let (space, work) = match self {
            Self::Run(run) => (run.space.clone(), Work::Run(run.id.clone())),
            Self::Demo(demo) => (Some(demo.space.clone()), Work::Demo(demo.execution.clone())),
            Self::Agent(agent) => (
                Some(agent.space.clone()),
                Work::Agent {
                    execution: agent.execution.clone(),
                    light: agent.light,
                },
            ),
        };
        let (band, _) = self.rank(ranks);
        Stop {
            space,
            work,
            band: Some(band),
        }
    }

    /// What its stop costs, least first: the lowest rank first, then the
    /// least loss, then the tie-breaks of its kind.
    fn cost(self, ranks: &Ranks, memory: &MemoryBelow) -> impl Ord + use<> {
        let (rank, place) = self.rank(ranks);
        let agent = match self {
            Self::Agent(agent) => Some(agent),
            Self::Run(_) | Self::Demo(_) => None,
        };
        (
            rank,
            self.loss(),
            agent.is_some_and(|agent| agent.light),
            agent.and_then(|agent| agent.interacted_at),
            // The most memory first, and one without a reading after those
            // with one.
            agent.map(|agent| std::cmp::Reverse(memory.of(&agent.space))),
            // Only agents order by their space's place: commands and demos
            // go newest first across spaces.
            agent.map(|_| std::cmp::Reverse(place)),
            agent.and_then(|agent| agent.idle_since),
            self.age(),
        )
    }

    /// Its rank and place in the start order: a seed build's goes ahead of
    /// every space's, and the rest take their space's.
    fn rank(self, ranks: &Ranks) -> (Band, usize) {
        match self {
            Self::Run(RunningRun { space: None, .. }) => (Band::First, usize::MAX),
            Self::Run(RunningRun {
                space: Some(space), ..
            }) => ranks.of(space),
            Self::Demo(demo) => ranks.of(&demo.space),
            Self::Agent(agent) => ranks.of(&agent.space),
        }
    }

    fn loss(self) -> Loss {
        match self {
            Self::Run(run) if run.paused => Loss::PausedCommand,
            Self::Run(_) => Loss::Command,
            Self::Demo(_) => Loss::Demo,
            Self::Agent(agent) if agent.idle_since.is_some() => Loss::IdleAgent,
            Self::Agent(_) => Loss::WorkingAgent,
        }
    }

    fn age(self) -> Age {
        match self {
            Self::Run(run) => Age::For(run.running_for),
            Self::Demo(demo) => Age::Since(std::cmp::Reverse(demo.started)),
            Self::Agent(agent) => Age::For(agent.running_for),
        }
    }
}

/// How long work has run, the newest least. One kind of work always gives
/// the same variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Age {
    /// A duration rather than a start time, so that of work started in one
    /// second the newest still goes first.
    For(Duration),
    Since(std::cmp::Reverse<UnixTime>),
}

/// The running commands, demos and agents, lowest rank first, each agent
/// after every agent below its space, leaving out the agents above an
/// unreachable space.
fn lowest_rank_first<'a>(
    running: &'a Running,
    ranks: &Ranks,
    memory: &MemoryBelow,
) -> Vec<Held<'a>> {
    let mut left: Vec<Held> = (running.runs.iter().map(Held::Run))
        .chain(running.demos.iter().map(Held::Demo))
        .chain(agents_not_above_unreachable(running).map(Held::Agent))
        .collect();
    let mut below = AgentsBelow::count(&running.parents, &left);
    let mut order = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let next = (0..left.len())
            .filter(|&at| below.has_none(&left[at]))
            .min_by_key(|&at| left[at].cost(ranks, memory));
        // The tree has no cycle, so some agent always has none below it.
        let Some(at) = next else {
            order.append(&mut left);
            break;
        };
        let work = left.swap_remove(at);
        below.leave(&work);
        order.push(work);
    }
    order
}

fn agents_not_above_unreachable(running: &Running) -> impl Iterator<Item = &RunningAgent> {
    let held: HashSet<&SpaceId> = (running.unreachable.iter())
        .flat_map(|space| ancestors(&running.parents, space))
        .collect();
    (running.agents.iter()).filter(move |agent| !held.contains(&agent.space))
}

/// How many agents of the order's work are left below each space.
struct AgentsBelow<'a> {
    parents: &'a HashMap<SpaceId, SpaceId>,
    counts: HashMap<&'a SpaceId, usize>,
}

impl<'a> AgentsBelow<'a> {
    fn count(parents: &'a HashMap<SpaceId, SpaceId>, work: &[Held<'a>]) -> Self {
        let mut below = Self {
            parents,
            counts: HashMap::new(),
        };
        for agent in work.iter().filter_map(Held::agent) {
            for above in ancestors(parents, &agent.space) {
                *below.counts.entry(above).or_default() += 1;
            }
        }
        below
    }

    fn has_none(&self, work: &Held) -> bool {
        work.agent()
            .is_none_or(|agent| (self.counts.get(&agent.space)).is_none_or(|count| *count == 0))
    }

    fn leave(&mut self, work: &Held<'a>) {
        let Some(agent) = work.agent() else {
            return;
        };
        for above in ancestors(self.parents, &agent.space) {
            if let Some(count) = self.counts.get_mut(above) {
                *count -= 1;
            }
        }
    }
}

#[cfg(test)]
mod tests;
