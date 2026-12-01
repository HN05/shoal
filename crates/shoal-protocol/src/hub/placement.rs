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

/// Why a machine could not give the hub its capacity, so that the hub
/// places nothing by it. The hub keeps it until a report with the
/// machine's capacity gets through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Unreported {
    pub failed: Unreportable,
    /// The error, at most [`Unreported::ERROR_BYTES`] long.
    pub error: String,
}

shoal_states::states! {
    /// What a machine could not do to give the hub its capacity.
    Unreportable {
        /// Measure its capacity.
        Measure => "measure",
        /// Build or send the report of its spaces that carries it.
        Report => "report",
    }
}

impl Unreported {
    /// How long an error the hub keeps, as one line of `hub ls` shows it.
    pub const ERROR_BYTES: usize = 1024;

    /// That the machine `failed` with `error`.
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
