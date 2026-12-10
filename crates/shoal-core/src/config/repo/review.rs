use crate::agent::Agent;
use crate::config::options::Options;
use shoal_protocol::model::Actor;

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Serialize, Deserialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = Review)]
pub struct ReviewConfig {
    #[option(default = true)]
    pub post: Option<bool>,
    #[serde(deserialize_with = "crate::agent::configured")]
    pub agent: Option<Agent>,
    #[option(default = ReviewRequirement::default())]
    pub require_for_pr: Option<ReviewRequirement>,
    #[option(default = ReviewRequirement::default())]
    pub require_for_ready: Option<ReviewRequirement>,
    #[option(default = ReviewRequirement::default())]
    pub require_for_merge: Option<ReviewRequirement>,
    #[option(default = 3)]
    pub design_check_after: Option<u32>,
    #[option(default = ReviewUnit::default())]
    pub unit: Option<ReviewUnit>,
}

/// What one review covers: a branch's whole change, or one of its commits.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewUnit {
    #[default]
    Pr,
    Commit,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewRequirement {
    #[default]
    Off,
    Agents,
    All,
}

pub(super) const REVIEW_REQUIREMENTS: &[&str] = &["off", "agents", "all"];

impl<'de> Deserialize<'de> for ReviewRequirement {
    /// Refuses any other value, a boolean too, naming those it takes.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Values;
        impl serde::de::Visitor<'_> for Values {
            type Value = ReviewRequirement;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                write!(formatter, "one of {}", REVIEW_REQUIREMENTS.join(", "))
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                match value {
                    "off" => Ok(ReviewRequirement::Off),
                    "agents" => Ok(ReviewRequirement::Agents),
                    "all" => Ok(ReviewRequirement::All),
                    other => Err(E::unknown_variant(other, REVIEW_REQUIREMENTS)),
                }
            }
        }
        deserializer.deserialize_any(Values)
    }
}

impl ReviewRequirement {
    pub fn holds(self, actor: Actor) -> bool {
        match self {
            Self::Off => false,
            Self::Agents => actor == Actor::Agent,
            Self::All => true,
        }
    }
}
