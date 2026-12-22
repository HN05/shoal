//! The running work that gives its memory back when higher-ranked work
//! takes it: idle agents the user is not engaged with, which sleep, and
//! `shoal run` commands. `docs/design/queue.md` says why the rest keeps its
//! memory.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use shoal_curves::Profile;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_schedule::stopping::{Stop, StopOrder, Work};

use super::concurrency::Build;
use super::state::{PauseState, RunningMeasured};
use super::target::{Giver, Giving};
use super::timeline::Running;
use crate::Agents;
use crate::capacity::{self, MachineCap};
use crate::control::idle_stop::Candidate;
use crate::daemon::Daemon;
use crate::engagement::FLOOR;
use crate::time::UnixTime;
use crate::turns::Turn;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::rank::Band;
use std::time::Duration;

#[derive(Debug, Default)]
pub struct Ranked {
    pub givers_in_stop_order: Vec<Giver>,
    pub builds_highest_first: Vec<Build>,
    /// The band each running build ranks in, where it ranks in one.
    pub build_bands: HashMap<Build, Band>,
}

impl Agents {
    /// The running work that gives its memory back, each with what it holds
    /// and has yet to use, at `now`, where an agent's start counts at
    /// `agent` and a build at no more than `cap`.
    pub async fn memory_givers(
        &self,
        daemon: &dyn Daemon,
        now: UnixTime,
        (agent, cap): (u64, MachineCap),
    ) -> Result<Ranked> {
        // An agent with work in flight outside its process group counts as
        // working, as its sleep would find it.
        let effective = self.agent_turns().await?;
        let candidates = self.idle_candidates(daemon, &effective).await?;
        let turns: HashMap<ExecutionId, Turn> = (candidates.iter())
            .map(|candidate| (candidate.execution.clone(), candidate.turn))
            .collect();
        let order = self.stop_order(daemon, &turns).await;
        let owned = self.owned_memory(turns.keys().cloned().collect()).await?;
        let commands: HashMap<_, _> = (self.agent_queue.running_measured().into_iter())
            .filter_map(|run| Some((run.id.clone(), CommandGiver::of(&run.capped(cap))?)))
            .collect();
        let mut givers = Vec::new();
        let mut builds = Vec::new();
        let mut build_bands = HashMap::new();
        for stop in order.stops() {
            let build = match (&stop.work, &stop.space) {
                (Work::Run(id), _) => Some(Build::Run(id.clone())),
                (Work::Job, Some(space)) => Some(Build::Job(space.clone())),
                _ => None,
            };
            if let Some(build) = build {
                build_bands.extend(stop.band.map(|band| (build.clone(), band)));
                builds.push(build);
            }
            let Some(band) = stop.band else {
                continue;
            };
            let giver = match &stop.work {
                // A seed build ranks above every space, so nothing takes
                // its memory.
                Work::Run(id) if stop.space.is_some() => {
                    (commands.get(id)).map(|command| command.giver(id, band))
                }
                Work::Agent { execution, .. } => {
                    let idle = (candidates.iter()).find(|idle| idle.execution == *execution);
                    let sleeps = match idle {
                        Some(idle) => {
                            let sleeper = (&order, stop, idle);
                            let owns = owned.get(&idle.execution).copied();
                            self.sleeper(daemon, sleeper, (now, owns), agent).await?
                        }
                        None => None,
                    };
                    sleeps.map(|(work, cost)| Giver::new(work, band, cost))
                }
                Work::Run(_) | Work::Demo(_) | Work::Job => None,
            };
            givers.extend(giver);
        }
        builds.reverse();
        Ok(Ranked {
            givers_in_stop_order: givers,
            builds_highest_first: builds,
            build_bands,
        })
    }

    /// What the idle `candidate`, which `stop` of `order` stops, gives
    /// back by sleeping for higher-ranked work at `now`, where its own
    /// processes hold `owns`, as [`sleep_gives`] decides from what this
    /// reads, an agent's start counting at `agent`.
    async fn sleeper(
        &self,
        daemon: &dyn Daemon,
        (order, stop, candidate): (&StopOrder, &Stop, &Candidate),
        (now, owns): (UnixTime, Option<u64>),
        agent: u64,
    ) -> Result<Option<(Giving, u64)>> {
        let space = &candidate.workspace_id;
        let facts = SleepFacts {
            light: candidate.light,
            settling: candidate.turn.since + FLOOR > now,
            below: order.with_agents_below(stop).len() > 1,
            beside: self.agents_running_in(space).await > 1,
            engaged: self.engaged(space),
            holds_slot: !daemon.spaces().space_by_id(space).await?.done(),
            warming: (self.agent_age(&candidate.execution).await)
                .is_some_and(|age| age < crate::capacity::WARM_UP),
            freed: owns,
        };
        let giving = Giving::Agent(candidate.execution.clone());
        Ok(sleep_gives(&facts, agent).map(|cost| (giving, cost)))
    }

    /// What the processes of each of `executions` hold, which its stop
    /// ends: those that carry its identity, as protection stops them. A
    /// space's usage also counts processes nothing ties to the agent, such
    /// as a server a hook started, which its sleep leaves running.
    async fn owned_memory(
        &self,
        executions: HashSet<ExecutionId>,
    ) -> Result<HashMap<ExecutionId, u64>> {
        if executions.is_empty() {
            return Ok(HashMap::new());
        }
        let marked = self.inventories.scan_executions(executions).await?;
        let summed = tokio::task::spawn_blocking(move || {
            let mut owned: HashMap<ExecutionId, u64> = HashMap::new();
            for (execution, process) in marked {
                let read = crate::process::usage::read(process.pid).ok().flatten();
                let memory = read.map_or(0, |reading| reading.memory);
                let held = owned.entry(execution).or_default();
                *held = held.saturating_add(memory);
            }
            owned
        });
        Ok(summed.await?)
    }

    /// How many agents run in `space`.
    pub(crate) async fn agents_running_in(&self, space: &SpaceId) -> usize {
        (self.executions)
            .with_agents(|agents| {
                (agents.values())
                    .filter(|agent| agent.running() && agent.workspace_id == *space)
                    .count()
            })
            .await
    }

    /// How long the agent of `execution` has run, while it does.
    async fn agent_age(&self, execution: &ExecutionId) -> Option<std::time::Duration> {
        (self.executions)
            .with_agents(|agents| agents.get(execution).map(|agent| agent.running_for()))
            .await
    }
}

/// What decides whether an idle agent's sleep gives memory back, and how
/// much.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SleepFacts {
    /// It is light, freeing too little to count.
    pub(crate) light: bool,
    /// Its hooks have yet to settle since its turn ended.
    pub(crate) settling: bool,
    /// An agent runs below it, which keeps it running.
    pub(crate) below: bool,
    /// Another agent runs in its space, whose usage counts both.
    pub(crate) beside: bool,
    /// The user is engaged with it.
    pub(crate) engaged: bool,
    /// Its space holds a slot, as a done one does not.
    pub(crate) holds_slot: bool,
    /// It started within the warm-up.
    pub(crate) warming: bool,
    /// What its own processes hold, which its sleep frees; none where none
    /// were found.
    pub(crate) freed: Option<u64>,
}

/// How long a command runs before it has shown its size: until then no
/// higher-ranked work pauses or stops it.
pub(crate) const SHOWS_SIZE: Duration = Duration::from_secs(60);

/// An admitted command as higher-ranked work weighs giving its memory
/// back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandGiver {
    gives: Gives,
    ends_in: Option<Duration>,
    settling: bool,
    /// It passed the booking of a build ranked above it, predicted to end
    /// first, and ran past that prediction: it gives way to any claim.
    overran_booking: bool,
}

impl CommandGiver {
    /// What `run` gives back and how long it has left, none while its
    /// pause has yet to show what its reclaim freed or when it was started
    /// by hand.
    pub(crate) fn of(run: &RunningMeasured) -> Option<Self> {
        if run.by_hand {
            return None;
        }
        let overran = run.runs_for.is_some_and(|runs_for| run.active > runs_for);
        Some(Self {
            gives: command_gives(run)?,
            ends_in: Running::command(run).and_then(|running| running.ends_in()),
            settling: run.active < SHOWS_SIZE,
            overran_booking: run.backfilled && overran,
        })
    }

    /// The giver of the command `id`, which ranks in `band` unless it
    /// overran the booking it passed.
    pub(crate) fn giver(&self, id: &QueueEntryId, band: Band) -> Giver {
        let band = match self.overran_booking {
            true => Band::Unranked,
            false => band,
        };
        Giver {
            work: Giving::Run(id.clone()),
            band,
            cost: self.gives.beside_margin.clone(),
            margin: self.gives.margin,
            ends_in: self.ends_in,
            settling: self.settling,
        }
    }
}

/// What a command gives back: beside its margin, in each step ahead, and
/// of the margin it has yet to use, which the running builds' pooled
/// reserve holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Gives {
    pub(crate) beside_margin: Profile,
    pub(crate) margin: u64,
}

/// What the admitted command `run` gives back by a pause or a stop: what
/// it holds and has yet to use while it runs, in each step as its curve
/// predicts, and what stays in RAM once paused. A command whose pause has
/// yet to show what its reclaim freed gives nothing more meanwhile.
pub(crate) fn command_gives(run: &RunningMeasured) -> Option<Gives> {
    match run.pause {
        PauseState::Running => {
            let margin = capacity::unused_margin(run.expected, run.margin, run.using);
            Some(Gives {
                beside_margin: run.usage().map(|bytes| bytes.saturating_sub(margin)),
                margin,
            })
        }
        PauseState::Reclaiming { .. } => None,
        PauseState::Paused { .. } => Some(Gives {
            beside_margin: Profile::flat(run.using),
            margin: 0,
        }),
    }
}

/// What an idle agent's sleep gives back, if it may sleep for higher-ranked
/// work, where an agent's start counts at `agent`: what its own processes
/// hold, and for a warming agent that holds a slot the start admission
/// reserves for it.
pub(crate) fn sleep_gives(facts: &SleepFacts, agent: u64) -> Option<u64> {
    let kept = facts.light || facts.settling || facts.below || facts.beside || facts.engaged;
    if kept {
        return None;
    }
    let freed = facts.freed?;
    let released = if facts.warming && facts.holds_slot {
        agent
    } else {
        0
    };
    Some(freed + released)
}

#[cfg(test)]
mod tests;
