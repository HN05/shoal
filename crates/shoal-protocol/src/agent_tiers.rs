//! The agent tiers a launch chooses its profile from, and which other
//! profiles a running agent may switch to when its own runs out.
use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use crate::agent::Agent;

/// Profiles of equal standing, which launches spread across. Config writes
/// a tier of one profile as its name alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "WrittenTier", into = "WrittenTier")]
pub struct AgentTier(Vec<Agent>);

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum WrittenTier {
    One(Agent),
    Equals(Vec<Agent>),
}

impl From<WrittenTier> for AgentTier {
    fn from(written: WrittenTier) -> Self {
        match written {
            WrittenTier::One(agent) => Self(vec![agent]),
            WrittenTier::Equals(agents) => Self(agents),
        }
    }
}

impl From<AgentTier> for WrittenTier {
    fn from(tier: AgentTier) -> Self {
        match <[Agent; 1]>::try_from(tier.0) {
            Ok([agent]) => Self::One(agent),
            Err(agents) => Self::Equals(agents),
        }
    }
}

impl AgentTier {
    pub fn new(agents: Vec<Agent>) -> Self {
        Self(agents)
    }

    pub fn agents(&self) -> &[Agent] {
        &self.0
    }
}

/// Tiers of profiles, best first. A launch that names no agent takes a
/// profile of the highest tier that has one available.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct AgentTiers(Vec<AgentTier>);

impl AgentTiers {
    pub fn new(tiers: Vec<AgentTier>) -> Self {
        Self(tiers)
    }

    pub fn tiers(&self) -> &[AgentTier] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|tier| tier.0.is_empty())
    }

    /// Every profile of every tier, best tier first.
    pub fn agents(&self) -> impl Iterator<Item = &Agent> {
        self.0.iter().flat_map(|tier| tier.agents())
    }

    /// The tier of `agent`, counted from 0 for the best, if any.
    pub fn tier_of(&self, agent: &Agent) -> Option<usize> {
        (self.0.iter()).position(|tier| tier.0.contains(agent))
    }

    /// Refuse an invalid name, an empty tier and a profile in two places,
    /// which leave its standing unclear.
    pub fn validate(&self) -> anyhow::Result<()> {
        let mut seen = std::collections::BTreeSet::new();
        for tier in &self.0 {
            anyhow::ensure!(!tier.0.is_empty(), "an agent tier needs a profile");
            for agent in &tier.0 {
                agent.name().parse::<Agent>()?;
                anyhow::ensure!(
                    seen.insert(agent),
                    "agent {agent} is in more than one place of the agent tiers"
                );
            }
        }
        Ok(())
    }
}

/// A name that groups the profiles a user counts as the same agent.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub struct AgentFamily(String);

impl std::str::FromStr for AgentFamily {
    type Err = anyhow::Error;

    fn from_str(name: &str) -> anyhow::Result<Self> {
        name.to_owned().try_into()
    }
}

impl TryFrom<String> for AgentFamily {
    type Error = anyhow::Error;

    fn try_from(name: String) -> anyhow::Result<Self> {
        crate::validate::lowercase_name("agent family", &name)?;
        Ok(Self(name))
    }
}

impl From<AgentFamily> for String {
    fn from(family: AgentFamily) -> Self {
        family.0
    }
}

states!(
    /// Which profiles a running agent whose own profile ran out may switch
    /// to.
    ProfileSwitch: ValueEnum {
        /// Every profile of the agent tiers.
        Any => "any",
        /// Only the profiles of the agent's own harness, which resume its
        /// session.
        Harness => "harness",
        /// None: the agent waits for its profile's limit to lift.
        Off => "off",
    }
);

/// The agent settings a space has of its own, over its mode's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceAgentSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiers: Option<AgentTiers>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch: Option<ProfileSwitch>,
    /// The families whose profiles come last in their tiers.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub avoid: BTreeSet<AgentFamily>,
}

impl SpaceAgentSettings {
    pub fn is_empty(&self) -> bool {
        self.tiers.is_none() && self.switch.is_none() && self.avoid.is_empty()
    }

    /// Each key of `self`, else of `under`.
    pub fn over(self, under: Self) -> Self {
        Self {
            tiers: self.tiers.or(under.tiers),
            switch: self.switch.or(under.switch),
            avoid: match self.avoid.is_empty() {
                true => under.avoid,
                false => self.avoid,
            },
        }
    }
}

/// A change of a space's own agent settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentSettingsChange {
    #[default]
    Unchanged,
    /// Set the keys it gives, keeping the others.
    Set(SpaceAgentSettings),
    /// Drop them all, so the space follows its mode's.
    Defaults,
}

impl AgentSettingsChange {
    pub fn is_empty(&self) -> bool {
        *self == Self::Unchanged
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        let Self::Set(set) = self else {
            return Ok(());
        };
        anyhow::ensure!(!set.is_empty(), "no agent setting given");
        set.tiers.as_ref().map_or(Ok(()), AgentTiers::validate)
    }

    /// The settings `own` has after this change.
    pub fn applied(&self, own: SpaceAgentSettings) -> SpaceAgentSettings {
        match self {
            Self::Unchanged => own,
            Self::Set(set) => set.clone().over(own),
            Self::Defaults => SpaceAgentSettings::default(),
        }
    }
}

#[cfg(test)]
mod tests;
