//! What a placement policy reads, as the hub builds it.
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_states::states;
use shoal_time::UnixTime;

use super::speeds::Speed;

/// The start to place and the machines connected to the hub, the caller's
/// among them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Snapshot {
    pub request: Request,
    pub machines: Vec<Machine>,
}

/// A start that names no machine, by what it says whatever machine it goes
/// to. Each machine resolves the rest under its own settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Request {
    /// The origin of the repository it starts in, by the key machines
    /// match repositories by, which the caller's machine has registered
    /// unless `origin_elsewhere`; none for a chat without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The ref a new branch starts from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// The agent it starts; none for a CI job, which starts none and is
    /// always heavy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentStart>,
    /// How long its work lasts, which decides the machines it may go to.
    pub lifetime: Lifetime,
    /// The machine the start was made on.
    pub caller: MemberId,
    /// The machine of the space it goes below, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<MemberId>,
    /// The machines it dropped out of before its launch, which it goes to
    /// no more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<MemberId>,
    /// The caller's machine lacks the `origin` that only other machines
    /// register, so the start goes to one of those.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub origin_elsewhere: bool,
}

/// The agent a start starts, as far as the start names it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentStart {
    /// Its tool; none for each machine's default agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Its mode; none for the one its labels select on each machine, else
    /// the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// The labels of the issue or PR it starts on, as the forge gives them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// The modes it may start in, by the space they start; its labels
    /// select only among them.
    #[serde(default, skip_serializing_if = "Fit::is_any")]
    pub fit: Fit,
}

/// The spaces a start's mode must start: with a worktree or without, as
/// `worktree` says, a worktree on a branch or at a commit as `branch` says,
/// and in a repository or not as `repository` says; either where none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Fit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<bool>,
}

impl Fit {
    /// Whether it admits every mode.
    pub fn is_any(&self) -> bool {
        *self == Self::default()
    }

    /// Whether `mode` starts a space it admits.
    pub fn admits(&self, mode: &Mode) -> bool {
        self.worktree
            .is_none_or(|worktree| worktree == mode.worktree)
            && self.branch.is_none_or(|branch| branch == mode.branch)
            && (self.repository).is_none_or(|repository| repository == mode.repository)
    }
}

states! {
    /// Whether an agent holds a heavy slot of its machine's admission.
    Weight {
        Light => "light",
        Heavy => "heavy",
    }
}

states! {
    /// How long a start's work lasts.
    Lifetime {
        /// Work its user comes back to, such as an agent's workspace, which
        /// needs a machine that stays reachable.
        Lasting => "lasting",
        /// Work nothing keeps once it ends, such as a `--disposable`
        /// workspace, which any machine may run while it is connected.
        Disposable => "disposable",
    }
}

/// A connected machine as the hub last heard of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Machine {
    pub id: MemberId,
    pub name: String,
    /// Whether it stays reachable, so lasting work may count on it.
    pub always_on: bool,
    /// What it last reported of its repositories, agents and queue; none
    /// before its first report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<Capacity>,
    /// Its speed at the start's repository's work; none where it shares no
    /// run with another machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<Speed>,
    /// The repositories it alone serves, as the hub reckons them.
    #[serde(default, skip_serializing_if = "Exclusive::is_empty")]
    pub exclusive: Exclusive,
}

/// What a machine reports of its repositories, the agents it can launch
/// and its queue's room.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Capacity {
    /// Its registered repositories, each with what a launch there starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<Registered>,
    /// What a launch outside a repository starts, under its global and
    /// shared config.
    #[serde(flatten)]
    pub launches: Launches,
    /// Its `max_heavy_agents` when fixed, `0` for a machine that runs no
    /// heavy agents; none under `dynamic`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_heavy_agents: Option<u32>,
    /// The heavy agents its admission would start now: at most one while
    /// memory protection paces starts, and otherwise each start its count
    /// and disk allow. None while its memory reads anything but healthy.
    pub heavy_free: u32,
    /// Whether its admission would start a light agent now, which only a
    /// critical or missing reading or low disk holds back. False while its
    /// memory reads anything but healthy.
    pub light_free: bool,
    /// The bytes of memory new work may use before its warning threshold,
    /// beside what its running work is expected to use; none while it
    /// reads none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_free: Option<u64>,
    /// The heavy agents waiting in its queue for room, without restores
    /// that wait for an update that has not come.
    pub heavy_waiting: u32,
    /// Whether its user walked away, so it admits nothing new.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub away: bool,
    /// Since when its user paused it, so it admits nothing new until they
    /// unpause it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<UnixTime>,
    /// Whether it may soon go dark, so it takes no lasting work.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub at_risk: bool,
}

/// A repository a machine registered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Registered {
    /// Its origin, by the key machines match repositories by.
    pub origin: String,
    /// What a launch there starts, under the repository's settings.
    #[serde(flatten)]
    pub launches: Launches,
    /// What it asks of the machine, none while it asks nothing.
    #[serde(default, skip_serializing_if = "Demand::is_none")]
    pub demand: Demand,
}

/// What a launch on a machine starts under one of its settings, as the
/// launch resolves them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Launches {
    /// The agents it can launch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<String>,
    /// The agent a start that names none launches, none where the settings
    /// name none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_agent: Option<String>,
    /// The modes a start may take.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<Mode>,
}

/// A mode a machine's settings define.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Mode {
    pub name: String,
    /// Whether it opens a worktree for the space it starts.
    pub worktree: bool,
    /// Whether a new worktree of it is on a branch, rather than at a commit.
    pub branch: bool,
    /// Whether it starts its space in a repository.
    pub repository: bool,
    /// The forge label of the issues and PRs a start that names no mode
    /// takes it for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub weight: Weight,
}

/// How far back the demand a machine reports reaches.
pub const DEMAND_WINDOW: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// What a repository asks of a machine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Demand {
    /// How long it kept the machine busy over the last [`DEMAND_WINDOW`]:
    /// its heavy agents' running time and its CI jobs' and commands'
    /// durations, in seconds.
    pub busy_seconds: u64,
    /// Its heavy agents waiting in the machine's queue for room.
    pub heavy_waiting: u32,
}

impl Demand {
    /// Whether it asks nothing: no busy time and no heavy work waiting.
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }
}

impl std::ops::AddAssign for Demand {
    fn add_assign(&mut self, other: Self) {
        self.busy_seconds = self.busy_seconds.saturating_add(other.busy_seconds);
        self.heavy_waiting = self.heavy_waiting.saturating_add(other.heavy_waiting);
    }
}

/// The repositories a machine alone serves: those no other connected
/// `always_on` machine has registered, with their summed demand.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Exclusive {
    /// Their origins.
    pub repositories: Vec<String>,
    #[serde(flatten)]
    pub demand: Demand,
}

impl Exclusive {
    /// The repositories the machine of `capacity` alone serves beside the
    /// connected `always_on` machines of `others`.
    pub fn among<'a>(capacity: &Capacity, others: impl IntoIterator<Item = &'a Capacity>) -> Self {
        let others: Vec<_> = others.into_iter().collect();
        let mut exclusive = Self::default();
        for registered in &capacity.repositories {
            let origin = &registered.origin;
            if others
                .iter()
                .any(|other| other.registered(origin).is_some())
            {
                continue;
            }
            exclusive.repositories.push(origin.clone());
            exclusive.demand += registered.demand;
        }
        exclusive
    }

    pub fn is_empty(&self) -> bool {
        self.repositories.is_empty()
    }

    /// Whether it leaves out the repository of `origin`, so that a start
    /// there is work of another repository; a start without one is.
    pub fn leaves_out(&self, origin: Option<&str>) -> bool {
        origin.is_none_or(|origin| !self.repositories.iter().any(|served| served == origin))
    }
}

impl Capacity {
    pub fn registered(&self, origin: &str) -> Option<&Registered> {
        (self.repositories.iter()).find(|registered| registered.origin == origin)
    }

    /// What a launch in the repository of `origin` starts, or outside a
    /// repository without one. A repository it has not reported, as the
    /// caller's may be, goes by what a launch outside one starts.
    pub fn launches_in(&self, origin: Option<&str>) -> &Launches {
        let registered = origin.and_then(|origin| self.registered(origin));
        registered.map_or(&self.launches, |registered| &registered.launches)
    }

    /// The agents it launches in the repository of `origin`, or outside a
    /// repository without one; none for a repository it has not reported.
    pub fn agents_in(&self, origin: Option<&str>) -> Option<&[String]> {
        match origin {
            Some(origin) => (self.registered(origin)).map(|r| &r.launches.agents[..]),
            None => Some(&self.launches.agents),
        }
    }
}

impl Machine {
    pub fn has_repository(&self, origin: &str) -> bool {
        (self.capacity.iter()).any(|capacity| capacity.registered(origin).is_some())
    }
}

impl Launches {
    pub fn mode(&self, name: &str) -> Option<&Mode> {
        self.modes.iter().find(|mode| mode.name == name)
    }
}

impl AgentStart {
    /// The tool it names, else the default `launches` names.
    pub fn agent_in<'a>(&'a self, launches: &'a Launches) -> Option<&'a str> {
        (self.agent.as_deref()).or(launches.default_agent.as_deref())
    }
}

#[cfg(test)]
mod tests;
