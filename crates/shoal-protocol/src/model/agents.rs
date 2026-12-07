//! Running agents, their reported state and sessions.
use crate::agent_ends::{EndCause, Wake};
use crate::state::AgentState;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

/// The turn state a space's agent last reported, and since when.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentStatus {
    pub state: AgentState,
    pub since: crate::time::UnixTime,
    /// When the prompt cache of an agent idle since a turn ended expires,
    /// for an AI tool whose cache lifetime is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache_expires_at: Option<crate::time::UnixTime>,
}

/// Why protection stopped an agent, which its automatic restore follows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Protection {
    pub cause: EndCause,
    /// It stopped idle between turns, with nothing to do until an update.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub between_turns: bool,
}

impl Protection {
    /// What its waiting wrapper restores it after, which completes "once
    /// …". Recovery also waits for every other signal.
    pub fn wakes(&self) -> Wake {
        // A wrapper restores an agent load stopped only while recovery
        // takes healthy readings.
        self.cause.wakes(self.between_turns, true)
    }
}

/// Why Shoal put a space's agent to sleep and what wakes it: an asleep
/// agent comes back on its own through the agent queue, unlike a stopped
/// one, which waits for `shoal resume`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Asleep {
    pub cause: EndCause,
    /// It stopped idle between turns, with nothing to do until an update.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub between_turns: bool,
    /// Whether the healthy readings of `[machine.overload.recovery]` hold
    /// back its restore.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub readings: bool,
    /// The OOM kills of its agent since it last finished a turn, which name
    /// the sleep instead of its cause.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oom_kills: Option<OomBackoff>,
    /// The leases the agent keeps while it sleeps, which a space's status
    /// shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keeps: Vec<KeptLease>,
    /// What admission holds back its restore for once what wakes it has
    /// come, which a space's status shows: the agent stays asleep until a
    /// slot or room frees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_by: Option<super::queue::HeldBy>,
}

/// The OOM kills of an asleep agent, and the backoff they make its restore
/// wait out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OomBackoff {
    pub kills: u32,
    /// When its restore may start, while that lies ahead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<crate::time::UnixTime>,
}

impl Asleep {
    /// An agent asleep for `cause`, which stopped `between_turns`, with
    /// nothing else known.
    pub fn new(cause: EndCause, between_turns: bool) -> Self {
        Self {
            cause,
            between_turns,
            readings: false,
            oom_kills: None,
            keeps: Vec::new(),
            held_by: None,
        }
    }

    /// Why it sleeps: its OOM kills while it has any, else its cause.
    pub fn reason(&self) -> String {
        match self.oom_kills.map(|oom| oom.kills) {
            Some(1) => "OOM-killed once".to_owned(),
            Some(kills) => format!("OOM-killed {kills} times"),
            None => self.cause.to_string(),
        }
    }

    /// What wakes it, which completes "wakes once …": after its OOM backoff
    /// while that lasts, and once memory recovers besides what it waits for
    /// while the healthy readings hold its restore back.
    pub fn wakes_when(&self) -> String {
        let wakes = self.cause.wakes(self.between_turns, self.readings);
        let Some(oom) = self.oom_kills else {
            return wakes.to_string();
        };
        let after = (oom.until)
            .map(|until| format!(" after {}", until.local_minutes()))
            .unwrap_or_default();
        match (self.readings, wakes) {
            (false, wakes) => format!("{wakes}{after}"),
            (true, Wake::Queue) => format!("memory recovers{after}"),
            (true, wakes) => format!("{wakes} and memory recovers{after}"),
        }
    }
}

/// A lease an asleep agent keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptLease {
    pub kind: KeptKind,
    /// A simulator lease's name or a permit's pool; none for containers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// When Shoal stops it, for one that keeps something running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<crate::time::UnixTime>,
}

shoal_states::states!(
    /// What kind of lease an asleep agent keeps.
    KeptKind {
        Simulator => "simulator",
        Containers => "containers",
        Resource => "resource",
    }
);

/// The running turns of a space that an interrupt took: each agent, with
/// why Shoal could not interrupt it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InterruptedTurns {
    pub turns: Vec<TurnInterruption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TurnInterruption {
    pub agent: crate::agent::Agent,
    /// Why its turn still runs, when Shoal could not interrupt it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A connected agent, or an execution whose wrapper is gone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunningAgent {
    pub execution: ExecutionId,
    /// The workspace it runs in, or the chat it is the agent of.
    pub space_id: SpaceId,
    /// `None` for an execution whose wrapper is gone, which may have run an agent.
    pub agent: Option<crate::agent::Agent>,
    /// Whether its wrapper can start its session again.
    pub restorable: bool,
    /// The turn state the agent reported last; unknown after a daemon restart
    /// until it reports again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<crate::state::AgentState>,
    /// Whether an interrupt ended its last turn, which `shoal resume`
    /// continues.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub interrupted: bool,
    /// Where it runs in a terminal host, when its wrapper runs in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::sessions::Origin>,
    /// Why Shoal stopped it, while its wrapper waits to restore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Protection>,
    /// The executions it ran as before restarts started it in new wrappers,
    /// while this daemon runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub restarted_from: Vec<ExecutionId>,
}

impl RunningAgent {
    /// Whether it runs as `execution`, or ran as it before a restart
    /// started it in a new wrapper.
    pub fn ran_as(&self, execution: &ExecutionId) -> bool {
        self.execution == *execution || self.restarted_from.contains(execution)
    }
}

/// The session a workspace's agent reported last, which a new agent can
/// start from a fork of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentSession {
    /// Named as `--agent` names it.
    pub agent: crate::agent::Agent,
    pub session: AgentSessionId,
}

#[cfg(test)]
mod tests;
