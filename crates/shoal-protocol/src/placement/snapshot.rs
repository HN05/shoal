use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_states::states;
use shoal_time::UnixTime;

use super::speeds::Speed;
use crate::config::modes::BuildOutputs;
use crate::repository::OriginKey;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Snapshot {
    pub request: Request,
    pub machines: Vec<Machine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Request {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<OriginKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// The agent it starts; none for a CI job, which starts none and is
    /// always heavy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentStart>,
    pub lifetime: Lifetime,
    pub caller: MemberId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<MemberId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<MemberId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub origin_elsewhere: bool,
    /// What the start uses that exists only on the caller's machine, which
    /// alone ranks that machine first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caller_only: Vec<CallerOnly>,
    /// The machines known to hold a worktree the start reads or writes,
    /// which rank ahead of others: its home, then one with a replica.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holding: Vec<Holding>,
}

/// A machine with a copy of a worktree a start reads or writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Holding {
    pub machine: MemberId,
    pub copy: HeldCopy,
}

states! {
    /// Which copy of a worktree a machine holds.
    HeldCopy {
        Home => "home",
        Replica => "replica",
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentStart {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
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
    pub fn is_any(&self) -> bool {
        *self == Self::default()
    }

    pub fn admits(&self, mode: &Mode) -> bool {
        self.worktree
            .is_none_or(|worktree| worktree == mode.worktree)
            && self.branch.is_none_or(|branch| branch == mode.branch)
            && (self.repository).is_none_or(|repository| repository == mode.repository)
    }
}

states! {
    Weight {
        Light => "light",
        Heavy => "heavy",
    }
}

states! {
    /// What a start may use that exists only on its caller's machine.
    CallerOnly: Variants {
        /// A worktree whose files it copies, such as its parent's, or a
        /// checkpoint of one.
        Worktree => "worktree",
        /// The session it forks.
        Fork => "fork",
        /// The `--base` it builds on, which may hold unpushed work.
        Base => "base",
    }
}

states! {
    Lifetime {
        Lasting => "lasting",
        Disposable => "disposable",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Machine {
    pub id: MemberId,
    pub name: String,
    pub always_on: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<Capacity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<Speed>,
    #[serde(default, skip_serializing_if = "Exclusive::is_empty")]
    pub exclusive: Exclusive,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Capacity {
    #[serde(default, skip_serializing_if = "crate::labels::Sources::is_empty")]
    pub labels: crate::labels::Sources,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<Registered>,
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
    pub light_free: bool,
    /// The bytes of memory new work may use before its warning threshold,
    /// beside what its running work is expected to use; none while it
    /// reads none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_free: Option<u64>,
    pub heavy_waiting: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub away: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub at_risk: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Registered {
    pub origin: OriginKey,
    #[serde(flatten)]
    pub launches: Launches,
    #[serde(default, skip_serializing_if = "Demand::is_none")]
    pub demand: Demand,
    /// How long until its seed holds the default branch's tip under the
    /// current settings; none where it keeps no seed or cannot tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed_delay: Option<SeedDelay>,
}

/// The step by which placement ranks seed delays and a machine reports a
/// change of one, so a seed build's countdown sends no report each
/// measurement.
pub const SEED_DELAY_STEP: Duration = Duration::from_secs(60);

/// How long until a machine's seed of a repository holds the default
/// branch's tip under the current settings, in whole seconds: zero for a
/// current seed.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct SeedDelay {
    seconds: u64,
}

impl SeedDelay {
    pub const CURRENT: Self = Self { seconds: 0 };

    pub fn new(delay: Duration) -> Self {
        Self {
            seconds: delay.as_secs(),
        }
    }

    pub fn duration(self) -> Duration {
        Duration::from_secs(self.seconds)
    }

    /// The whole [`SEED_DELAY_STEP`]s it lasts.
    pub fn steps(self) -> u64 {
        self.seconds / SEED_DELAY_STEP.as_secs()
    }

    /// It rounded down to whole [`SEED_DELAY_STEP`]s.
    pub fn in_steps(self) -> Self {
        Self {
            seconds: self.steps() * SEED_DELAY_STEP.as_secs(),
        }
    }
}

/// Where a repository's seed stands against its default branch's tip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedProgress {
    /// It holds the tip's build under the current settings.
    Current,
    /// It holds another build, and one of the tip waits for its turn.
    Behind,
    /// A build of the tip runs, since `since`.
    Building { since: UnixTime },
    /// The tip's build failed, so it builds nothing until the branch or the
    /// settings change.
    Failed,
}

impl SeedProgress {
    /// How long at `now` until the seed holds the tip, where its builds
    /// take `build`: nothing for a current one, the rest of the build that
    /// runs, and a whole build for one behind, whose build waits. None
    /// without an estimate of its build, or a build to come, as after the
    /// tip's build failed.
    pub fn delay(self, build: Option<Duration>, now: UnixTime) -> Option<SeedDelay> {
        let delay = match self {
            Self::Current => Duration::ZERO,
            Self::Behind => build?,
            Self::Building { since } => build?.saturating_sub(now.duration_since(since)),
            Self::Failed => return None,
        };
        Some(SeedDelay::new(delay))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Launches {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<Mode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Mode {
    pub name: String,
    pub worktree: bool,
    pub branch: bool,
    pub repository: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub weight: Weight,
    /// Its new worktrees take no build outputs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub without_outputs: bool,
}

impl Mode {
    pub fn outputs(&self) -> BuildOutputs {
        BuildOutputs::of(!self.without_outputs)
    }
}

pub const DEMAND_WINDOW: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Demand {
    pub busy_seconds: u64,
    pub heavy_waiting: u32,
}

impl Demand {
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Exclusive {
    pub repositories: Vec<OriginKey>,
    #[serde(flatten)]
    pub demand: Demand,
}

impl Exclusive {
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

    pub fn leaves_out(&self, origin: Option<&OriginKey>) -> bool {
        origin.is_none_or(|origin| !self.repositories.iter().any(|served| served == origin))
    }
}

impl Capacity {
    pub fn registered(&self, origin: &OriginKey) -> Option<&Registered> {
        (self.repositories.iter()).find(|registered| &registered.origin == origin)
    }

    /// A repository it has not reported, as the caller's may be, goes by
    /// what a launch outside one starts.
    pub fn launches_in(&self, origin: Option<&OriginKey>) -> &Launches {
        let registered = origin.and_then(|origin| self.registered(origin));
        registered.map_or(&self.launches, |registered| &registered.launches)
    }

    pub fn agents_in(&self, origin: Option<&OriginKey>) -> Option<&[String]> {
        match origin {
            Some(origin) => (self.registered(origin)).map(|r| &r.launches.agents[..]),
            None => Some(&self.launches.agents),
        }
    }
}

impl Machine {
    pub fn has_repository(&self, origin: &OriginKey) -> bool {
        (self.capacity.iter()).any(|capacity| capacity.registered(origin).is_some())
    }
}

impl Launches {
    pub fn mode(&self, name: &str) -> Option<&Mode> {
        self.modes.iter().find(|mode| mode.name == name)
    }
}

impl AgentStart {
    pub fn agent_in<'a>(&'a self, launches: &'a Launches) -> Option<&'a str> {
        (self.agent.as_deref()).or(launches.default_agent.as_deref())
    }
}

#[cfg(test)]
mod tests;
