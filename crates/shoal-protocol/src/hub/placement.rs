use crate::placement::{Policy, Reason, SkippedBy};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Decision {
    pub machine: MemberId,
    pub name: String,
    #[serde(flatten)]
    pub reason: Reason,
    pub policy: Policy,
    /// Why the placer an `external` policy asks did not choose, so
    /// `balanced` did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unanswered: Option<Unanswered>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<Skipped>,
    /// The agent the start names, which a `no_agent` skip names; none for
    /// one that takes each machine's default, and for work that launches
    /// none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Whether no connected machine it may go to starts it now, so a start
    /// that may wait unplaced waits in the hub's pool instead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits: bool,
}

impl Decision {
    pub fn missing_agents(&self) -> impl Iterator<Item = (&str, String)> {
        let agent = self.agent.as_deref();
        (self.skipped.iter())
            .filter(|skipped| skipped.why == SkippedBy::NoAgent)
            .filter_map(move |skipped| Some((skipped.name.as_str(), missing_agent(agent?))))
    }
}

/// Why a machine cannot launch `agent`, which placement matches by name.
/// Its capacity report lists only the agents its config leaves on whose
/// tools its daemon's `PATH` finds, so either cause may hold.
pub fn missing_agent(agent: &str) -> String {
    format!(
        "cannot launch agent {agent}: its daemon cannot find the agent's tool on its PATH, or its config turns the agent off"
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Skipped {
    pub name: String,
    pub why: SkippedBy,
}

shoal_states::states! {
    Unanswered {
        NoPlacer => "no_placer",
        Late => "late",
        Failed => "failed",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Asked {
    pub number: u64,
    pub snapshot: crate::placement::snapshot::Snapshot,
}

/// Why a machine could not give the hub its capacity, so that the hub
/// places nothing by it. The hub keeps it until a report with the
/// machine's capacity gets through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Unreported {
    pub failed: Unreportable,
    pub error: String,
}

shoal_states::states! {
    Unreportable {
        Measure => "measure",
        Report => "report",
    }
}

impl Unreported {
    pub const ERROR_BYTES: usize = 1024;

    pub fn new(failed: Unreportable, error: &anyhow::Error) -> Self {
        let error = shoal_text::cut_bytes(format!("{error:#}"), Self::ERROR_BYTES);
        Self { failed, error }
    }
}

impl std::fmt::Display for Unreported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let failed = match self.failed {
            Unreportable::Measure => "could not measure its capacity",
            Unreportable::Report => "could not report its spaces",
        };
        write!(f, "{failed}: {}", self.error)
    }
}

#[cfg(test)]
mod tests;
