//! The agent tiers a space's launches choose their profile from: the
//! space's own, else its mode's, else `[agents]`'s.
use std::time::Duration;

use serde::{Deserialize, Serialize};
pub use shoal_protocol::agent_tiers::{AgentTier, AgentTiers, ProfileSwitch, SpaceAgentSettings};

use crate::agent::Agent;
use crate::config::{Effective, modes::ModeName, options::Options};
use shoal_protocol::time::UnixTime;

pub const DEFAULT_SWITCH_AFTER_MINUTES: u64 = 30;

/// A mode's `[modes.<name>.agents]`, whose keys override `[agents]`'s for
/// the mode's spaces.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = Self)]
pub struct ModeAgents {
    pub ranking: Option<AgentTiers>,
    pub switch: Option<ProfileSwitch>,
    pub switch_after_minutes: Option<u64>,
}

/// The agent tiers in effect for one space, with what it may switch to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentChoice {
    pub tiers: AgentTiers,
    pub switch: ProfileSwitch,
    /// How far off a limit's reset must be before an agent leaves its
    /// profile's harness or tier for it.
    pub switch_after: Duration,
}

impl Effective {
    /// The agent tiers of a space in `mode` with `own` settings: each key
    /// the space's own, else its mode's, else `[agents]`'s. Without any
    /// tiers, `agents.default` is the one tier.
    pub fn agent_choice(&self, mode: &ModeName, own: &SpaceAgentSettings) -> AgentChoice {
        let mode = (self.modes.get(mode.as_str())).map(|mode| &mode.agents);
        let mode = mode.cloned().unwrap_or_default();
        let tiers = (own.tiers.clone()).or(mode.ranking);
        let tiers = tiers.map_or_else(|| self.agent_tiers(), |tiers| self.or_default(tiers));
        let minutes = (mode.switch_after_minutes).unwrap_or(self.agents.switch_after_minutes);
        AgentChoice {
            tiers,
            switch: (own.switch).or(mode.switch).unwrap_or(self.agents.switch),
            switch_after: Duration::from_secs(minutes.saturating_mul(60)),
        }
    }

    /// The tiers of `[agents]`, which a mode's or a space's own replace.
    pub fn agent_tiers(&self) -> AgentTiers {
        self.or_default(self.agents.ranking.clone())
    }

    /// `tiers`, or without any, `agents.default` as the one tier.
    fn or_default(&self, tiers: AgentTiers) -> AgentTiers {
        match (tiers.is_empty(), &self.agents.default) {
            (true, Some(default)) => AgentTiers::new(vec![AgentTier::new(vec![default.clone()])]),
            _ => tiers,
        }
    }

    /// The AI tool `agent` runs as at the end of its bases, which a session
    /// of any profile of it resumes.
    pub fn harness(&self, agent: &Agent) -> Option<&str> {
        let tool = self.tools.get(agent.name())?;
        tool.lineage().last().map(String::as_str)
    }
}

/// What a launch chooses its profile by.
pub struct Standing<'a> {
    /// Whether a launch of the profile may start now.
    pub available: &'a dyn Fn(&Agent) -> bool,
    /// How many agents of the profile run on this machine.
    pub running: &'a dyn Fn(&Agent) -> usize,
}

/// The profile a launch takes from `tiers`: of the highest tier with an
/// available profile, the one with the fewest running agents, the first
/// of the tier on a tie.
pub fn launch_profile(tiers: &AgentTiers, standing: &Standing<'_>) -> Option<Agent> {
    (tiers.tiers().iter()).find_map(|tier| {
        (tier.agents().iter())
            .filter(|agent| (standing.available)(agent))
            .min_by_key(|agent| (standing.running)(agent))
            .cloned()
    })
}

/// How an agent continues on another profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Continues {
    /// It resumes its session under a profile of its own harness.
    Resumes,
    /// Another harness takes its work over in a new session, through the
    /// handoff `shoal convert agent` makes.
    HandsOff,
}

/// A profile an agent may switch to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub agent: Agent,
    pub continues: Continues,
    /// It switches whatever the limit's reset: a profile of the agent's
    /// own harness and tier, which resumes its session.
    pub at_once: bool,
}

/// The profiles an agent on `current` may switch to under `choice`, in the
/// order it tries them: those of its harness and tier; the rest of its
/// tier; then each lower tier, its harness first. An agent on a profile
/// outside the tiers counts every tier as lower, and none switches back to
/// a higher tier. `harness` names each profile's harness.
pub fn switch_candidates(
    choice: &AgentChoice,
    current: &Agent,
    harness: &dyn Fn(&Agent) -> Option<String>,
) -> Vec<Candidate> {
    if choice.switch == ProfileSwitch::Off {
        return Vec::new();
    }
    let own = harness(current);
    let continues = |agent: &Agent| match own.is_some() && harness(agent) == own {
        true => Continues::Resumes,
        false => Continues::HandsOff,
    };
    let tiers = choice.tiers.tiers();
    let from = choice.tiers.tier_of(current);
    let mut candidates = Vec::new();
    for (index, tier) in tiers.iter().enumerate().skip(from.unwrap_or(0)) {
        let mut others: Vec<Candidate> = (tier.agents().iter())
            .filter(|agent| *agent != current)
            .map(|agent| Candidate {
                agent: agent.clone(),
                continues: continues(agent),
                at_once: Some(index) == from && continues(agent) == Continues::Resumes,
            })
            .collect();
        others.sort_by_key(|candidate| candidate.continues == Continues::HandsOff);
        candidates.extend(others);
    }
    match choice.switch {
        ProfileSwitch::Harness => (candidates.into_iter())
            .filter(|candidate| candidate.continues == Continues::Resumes)
            .collect(),
        ProfileSwitch::Any | ProfileSwitch::Off => candidates,
    }
}

/// What holds an agent whose next turn would meet its profile's limit.
pub struct Limited {
    /// When the limit lifts, where known.
    pub until: Option<UnixTime>,
    pub now: UnixTime,
    /// A message from the user waits for the agent.
    pub user_waits: bool,
}

/// The first of `candidates` that is `available` and may take the agent
/// `limited` holds: one that switches at once, or any once the limit lifts
/// further off than `switch_after`, at an unknown time, or while the user
/// waits.
pub fn switch_profile(
    candidates: &[Candidate],
    available: &dyn Fn(&Agent) -> bool,
    limited: &Limited,
    switch_after: Duration,
) -> Option<Candidate> {
    let far = (limited.until).is_none_or(|until| until > limited.now + switch_after);
    let any = far || limited.user_waits;
    (candidates.iter())
        .find(|candidate| (candidate.at_once || any) && available(&candidate.agent))
        .cloned()
}

#[cfg(test)]
mod tests;
