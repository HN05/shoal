//! Message running agents when machine load nears a protection's stop
//! threshold, so they know of it before Shoal stops or cleans anything.
pub mod recipients;

use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_schedule::stopping::{Stop, Work};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use tokio::time::Instant;

use crate::{
    Agents, config::overload::Overload, control::stop_order::agent_memory, daemon::Daemon, log,
    messages::Delivery, shoal_dirs::Contents,
};
use recipients::Candidate;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Signal {
    Memory,
    Cpu,
    Disk,
}

/// A warning's text: the load it reports, the queued entries it holds,
/// and, where the agent of a workspace can relieve it in its own worktree,
/// how.
pub struct Warning {
    load: String,
    holding: usize,
    remedy: Option<String>,
}

impl Warning {
    /// This warning, once its load holds `holding` queued entries.
    pub fn holding(self, holding: usize) -> Self {
        Self { holding, ..self }
    }

    /// Its text for the agent of a space, which has a worktree as
    /// `worktree` says, and how it reaches the agent while idle. A remedy
    /// wakes the agent of a space with a worktree to act on it there;
    /// otherwise the warning waits for the agent's next turn. One that
    /// holds no queued entries is a heads-up that asks for nothing.
    fn for_space(&self, worktree: bool) -> (String, Delivery) {
        let load = match self.holding {
            0 => self.load.clone(),
            1 => format!("{} This holds back 1 queued entry now.", self.load),
            holding => format!(
                "{} This holds back {holding} queued entries now.",
                self.load
            ),
        };
        match (&self.remedy, self.holding) {
            (Some(remedy), _) if worktree => (format!("{load} {remedy}"), Delivery::Wake),
            (_, 0) => (format!("{load} {HEADS_UP}"), Delivery::NextTurn),
            _ => (load, Delivery::NextTurn),
        }
    }
}

/// When each space was last warned about each signal.
#[derive(Default)]
pub struct Warnings {
    sent: HashMap<(SpaceId, Signal), Instant>,
}

impl Warnings {
    /// Queue `warning` for each space a warning of `signal` goes to that has not
    /// been warned about `signal` within the repeat interval, including agents
    /// started since the last warning, as [`Warning::for_space`] gives it for
    /// the space.
    pub async fn warn(
        &mut self,
        agents: &Agents,
        daemon: &dyn Daemon,
        now: Instant,
        signal: Signal,
        warning: &Warning,
    ) {
        let repeat = Duration::from_secs(
            agents
                .config
                .current()
                .machine
                .overload
                .warning
                .repeat_minutes
                * 60,
        );
        self.sent
            .retain(|_, sent| now.duration_since(*sent) < repeat);
        for (space_id, worktree) in warned_spaces(agents, daemon, signal).await {
            let key = (space_id, signal);
            if self.sent.contains_key(&key) {
                continue;
            }
            let (message, delivery) = warning.for_space(worktree);
            if let Err(error) = agents
                .queue_agent_message_delivered(
                    &key.0,
                    shoal_daemon_base::alerts::AlertKind::LoadWarning,
                    message,
                    delivery,
                )
                .await
            {
                log!("pressure warning not queued: {error:#}");
            }
            self.sent.insert(key, now);
        }
    }
}

/// The spaces with a running agent that a warning of `signal` goes to, each
/// with whether it has a worktree: for memory the heaviest of those whose
/// agent protection could stop, for CPU and disk every one.
async fn warned_spaces(
    agents: &Agents,
    daemon: &dyn Daemon,
    signal: Signal,
) -> Vec<(SpaceId, bool)> {
    let spaces = running_agent_spaces(agents).await;
    match signal {
        Signal::Memory => {
            let candidates = memory_candidates(agents, daemon).await;
            let heaviest: HashSet<&SpaceId> =
                recipients::heaviest(&candidates).into_iter().collect();
            (spaces.into_iter())
                .filter(|(space, _)| heaviest.contains(space))
                .collect()
        }
        Signal::Cpu | Signal::Disk => spaces,
    }
}

/// Each space with a running agent, as a memory warning weighs it; without
/// the modes every agent counts as heavy, as in the stop order.
async fn memory_candidates(agents: &Agents, daemon: &dyn Daemon) -> Vec<Candidate> {
    let light = agents.light(daemon).await.unwrap_or_else(|error| {
        log!("agent weights unavailable to memory warnings: {error:#}");
        Default::default()
    });
    let mut stoppable: HashMap<SpaceId, bool> = HashMap::new();
    for (execution, space) in running_agents(agents).await {
        let stop = Stop {
            space: Some(space.clone()),
            work: Work::Agent {
                light: light.execution(&execution),
                execution,
            },
            band: None,
        };
        *stoppable.entry(space).or_default() |= agents.frees(daemon, &stop);
    }
    (stoppable.into_iter())
        .map(|(space, stoppable)| Candidate {
            memory_bytes: agent_memory(daemon, &space),
            space,
            stoppable,
        })
        .collect()
}

/// Each running agent with its space.
async fn running_agents(agents: &Agents) -> Vec<(ExecutionId, SpaceId)> {
    (agents.executions)
        .with_agents(|running| {
            (running.iter())
                .filter(|(_, agent)| agent.running())
                .map(|(id, agent)| (id.clone(), agent.workspace_id.clone()))
                .collect()
        })
        .await
}

/// Each space with a running agent, with whether it has a worktree, while
/// it is recorded; none when the spaces cannot be read, so the next check
/// warns them.
async fn running_agent_spaces(agents: &Agents) -> Vec<(SpaceId, bool)> {
    let running = agents.running_agent_workspaces().await;
    let worktrees = agents
        .store
        .read(move |db| {
            let worktrees: HashMap<_, _> = (shoal_store::spaces::all_facts(db.state()).into_iter())
                .map(|space| (space.id, space.worktree))
                .collect();
            Ok(worktrees)
        })
        .await;
    match worktrees {
        Ok(worktrees) => (running.into_iter())
            .filter_map(|id| Some((id.clone(), *worktrees.get(&id)?)))
            .collect(),
        Err(error) => {
            log!("pressure warning not queued: {error:#}");
            Vec::new()
        }
    }
}

/// What a warning without a remedy tells the agent: that it reports the
/// machine's load without asking the agent to change its work.
const HEADS_UP: &str = "This is information only; it needs no action from you.";

/// What a memory warning tells the agent of admission, which opens again
/// only once memory reads safe.
const HELD: &str =
    "New heavy agents, CI jobs and commands wait to start until memory is healthy again.";

/// The warning of memory pressure, the machine's or, where `limited`,
/// that of Shoal's work against its memory limit.
pub fn memory(settings: &Overload, limited: bool) -> Warning {
    let used = match limited {
        true => "RAM, or Shoal's work against its memory limit,",
        false => "RAM",
    };
    let level = if cfg!(target_os = "macos") && !limited {
        "Memory pressure is high: macOS reports warning pressure, and Shoal stops an agent at critical pressure.".to_owned()
    } else if cfg!(target_os = "macos") {
        format!(
            "Memory pressure is high: macOS reports warning pressure or Shoal's work passed {}% of its memory limit, and Shoal stops an agent at critical pressure or {}% of the limit.",
            settings.warning.memory_used_percent, settings.memory.used_percent,
        )
    } else {
        format!(
            "Memory pressure is high: {used} in use passed {}%, or every task stalled on memory {}% of the time, and Shoal stops an agent at {}% in use or once every task stalls {}% of the time for {} seconds.",
            settings.warning.memory_used_percent,
            settings.warning.memory_stall_percent,
            settings.memory.used_percent,
            settings.memory.stall_percent,
            settings.memory.sustained_seconds,
        )
    };
    Warning {
        load: format!("{level} {HELD}"),
        holding: 0,
        remedy: None,
    }
}

pub fn cpu(settings: &Overload) -> Warning {
    Warning {
        load: format!(
            "CPU use has been above {}% for {} seconds, so work runs slower; Shoal stops no work for CPU use.",
            settings.warning.cpu_used_percent, settings.warning.cpu_sustained_seconds,
        ),
        holding: 0,
        remedy: None,
    }
}

/// `available` describes the filesystem with the least free space.
pub fn disk(settings: &Overload, available: &str) -> Warning {
    Warning {
        load: format!(
            "Free disk space is low: {available}; Shoal stops running agents and tracked commands below {} GiB.",
            settings.disk.stop_free_gib,
        ),
        holding: 0,
        remedy: Some(format!(
            "Delete build output you no longer need in your own worktree, a whole directory or with its clean command, and avoid large downloads; leave other worktrees and Shoal's {} and {} alone.",
            Contents::Caches.directory(),
            Contents::Seed.directory(),
        )),
    }
}

#[cfg(test)]
mod tests;
