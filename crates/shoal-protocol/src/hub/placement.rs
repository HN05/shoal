//! Where the hub placed a start that named no machine, which the start's
//! answer carries so its caller can say where the space went and why.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_schedule::placement::{Policy, Reason, SkippedBy};

/// The machine the hub chose for a start, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Decision {
    pub machine: MemberId,
    /// The machine's name.
    pub name: String,
    #[serde(flatten)]
    pub reason: Reason,
    /// The policy that chose it.
    pub policy: Policy,
    /// Why the placer an `external` policy asks did not choose, so
    /// `balanced` did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unanswered: Option<Unanswered>,
    /// The connected machines the start could not go to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<Skipped>,
    /// The agent the start launches, which a `no_agent` skip names; none
    /// for work that launches none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

impl Decision {
    /// The machines it skipped as `no_agent`, each with why it cannot
    /// launch the start's agent.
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

/// A connected machine a start could not go to, by name, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Skipped {
    pub name: String,
    pub why: SkippedBy,
}

shoal_states::states! {
    /// Why the placer an `external` policy asks did not choose.
    Unanswered {
        /// No app registered as the placer.
        NoPlacer => "no_placer",
        /// The placer did not answer in time.
        Late => "late",
        /// The placer chose no connected machine with the start's
        /// repository and agent tool.
        Failed => "failed",
    }
}

/// A snapshot the hub asks the registered placer to place, which it
/// answers by `number`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Asked {
    pub number: u64,
    pub snapshot: shoal_schedule::placement::snapshot::Snapshot,
}

#[cfg(test)]
mod tests;
