//! The agent tiers a space's launches choose their profile from: the
//! space's own, else its mode's, else `[agents]`'s.
use std::time::Duration;

use serde::{Deserialize, Serialize};
pub use shoal_protocol::agent_tiers::{AgentTier, AgentTiers, ProfileSwitch, SpaceAgentSettings};

use crate::agent::Agent;
use crate::config::{Effective, modes::ModeName, options::Options};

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

#[cfg(test)]
mod tests;
