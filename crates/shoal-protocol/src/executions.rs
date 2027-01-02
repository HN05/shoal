use crate::space_names::SpaceName;
use shoal_ids::execution_ids::ExecutionId;
use std::time::Duration;
#[cfg(unix)]
use std::{fs, io, path::Path};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use crate::{
    agent::ModelChoice,
    processes::Identity,
    sessions::Origin,
    state::{AgentState, TurnFailure},
};
use shoal_ids::agent_session_ids::AgentSessionId;

states!(
    ExecutionKind {
        Command => "command",
        Merge => "merge",
        Setup => "setup",
    }
);

/// The variants go from the largest share of the machine's CPU and disk time
/// to the smallest, as `docs/design/protection.md` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Daemon,
    Agent,
    Work,
}

states!(
    /// How an agent's launch opens the new session it begins.
    NewSession: ValueEnum {
        /// With a first message, which starts its first turn.
        Prompted => "prompted",
        /// At an empty prompt, where the wrapper's wake prompt starts its
        /// first turn.
        Unprompted => "unprompted",
        /// At an empty prompt the wrapper cannot prompt, where the user
        /// starts its first turn.
        AwaitsUser => "awaits-user",
    }
);

#[derive(Debug, Clone)]
pub struct TrackedAgent {
    pub name: crate::agent::Agent,
    pub model: crate::agent::ModelChoice,
    pub mode: crate::config::modes::ModeName,
    pub narrowing: crate::config::permissions::PermissionsConfig,
    /// None when it continues a session, as a restore does.
    pub new_session: Option<NewSession>,
}

#[cfg(any(test, feature = "test-support"))]
impl TrackedAgent {
    pub fn named(name: impl Into<crate::agent::Agent>) -> Self {
        Self {
            narrowing: Default::default(),
            name: name.into(),
            model: Default::default(),
            mode: crate::config::modes::ModeName::DEFAULT,
            new_session: None,
        }
    }
}

/// The least time between dynamic starts, so their first reads do not collide.
pub const STAGGER: Duration = Duration::from_secs(10);

/// What tells a file at a path apart from its replacement. It follows
/// symlinks, so retargeting a link, renaming another file over it or rewriting
/// it in place all change the identity.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct FileIdentity {
    device: u64,
    inode: u64,
    size: u64,
    modified: std::time::SystemTime,
}

#[cfg(unix)]
impl FileIdentity {
    pub fn of(path: &Path) -> io::Result<Self> {
        use std::os::unix::fs::MetadataExt as _;
        let metadata = fs::metadata(path)?;
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.len(),
            modified: metadata.modified()?,
        })
    }

    /// Whether another file now sits at `path`. A missing or unreadable file
    /// is no replacement.
    pub fn replaced_at(&self, path: &Path) -> bool {
        Self::of(path).is_ok_and(|current| current != *self)
    }
}

states!(
    /// How far a stop has progressed, so reconciliation after a daemon
    /// interruption knows which wrapper transition was still expected.
    Stage {
        Stopping => "stopping",
        Stopped => "stopped",
    }
);

states!(
    Restorer {
        User => "user",
        Wrapper => "wrapper",
        Queue => "queue",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Record {
    pub agent: crate::agent::Agent,
    /// Why it stopped; unknown for an agent a wrapper of an earlier release
    /// saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<crate::agent_ends::EndCause>,
    /// Unknown for records saved before stages existed, which may come from
    /// either side of the stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<Stage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<Identity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<AgentSessionId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied: Option<Copied>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub converted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<HandoffBrief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<crate::model::RestartBrief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<AgentState>,
    #[serde(default, flatten)]
    pub model: ModelChoice,
    pub mode: crate::config::modes::ModeName,
    #[serde(
        default,
        skip_serializing_if = "crate::config::permissions::PermissionsConfig::is_empty"
    )]
    pub narrowing: crate::config::permissions::PermissionsConfig,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_load: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HandoffBrief {
    pub told: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Copied {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub earlier_files: bool,
    /// It is no copy: a restored space's agent whose session another space
    /// holds, which forks it so both go on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held_elsewhere: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Stop {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<crate::agent_ends::EndCause>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<crate::time::UnixTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoppedAgent {
    pub execution: ExecutionId,
    pub record: Record,
    pub stopped_at: crate::time::UnixTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LastSession {
    /// The execution the agent ran as, which `--execution` selects. Its file
    /// is named after it.
    pub execution: ExecutionId,
    pub agent: crate::agent::Agent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<AgentSessionId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied: Option<Copied>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub converted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<HandoffBrief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<crate::model::RestartBrief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<Stop>,
    /// Unknown for an agent without hooks, which counts as mid-turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<AgentState>,
    #[serde(default, flatten)]
    pub model: ModelChoice,
    pub mode: crate::config::modes::ModeName,
    #[serde(
        default,
        skip_serializing_if = "crate::config::permissions::PermissionsConfig::is_empty"
    )]
    pub narrowing: crate::config::permissions::PermissionsConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TurnRetry {
    pub failure: TurnFailure,
    /// The attempt the retry makes or made, from 1.
    pub attempt: u32,
    pub due_at: crate::time::UnixTime,
    pub delivered: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailedTurn {
    pub failure: TurnFailure,
    pub resets_at: Option<crate::time::UnixTime>,
}

impl From<TurnFailure> for FailedTurn {
    fn from(failure: TurnFailure) -> Self {
        Self {
            failure,
            resets_at: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProxyRetry {
    pub failure: TurnFailure,
    /// The attempt that failed, from 1.
    pub attempt: u32,
    pub next_at: crate::time::UnixTime,
}

states!(
    ServiceLimit {
        RateLimited => "rate_limited",
        Exhausted => "exhausted",
    }
);

states!(
    UpstreamApi {
        AnthropicMessages => "anthropic_messages",
        OpenAiResponses => "openai_responses",
    }
);

/// An opaque fingerprint of the key a proxy sends its upstream, which tells
/// accounts apart without naming the key.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct AccountFingerprint(String);

impl AccountFingerprint {
    pub fn of_digest(digest: String) -> Self {
        Self(digest)
    }
}

#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
pub struct UpstreamAccount {
    pub upstream: String,
    pub account: AccountFingerprint,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct LimitKey {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<UpstreamAccount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpstreamLimit {
    pub limit: ServiceLimit,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<crate::time::UnixTime>,
    /// When its `Retry-After` alone said to try again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<crate::time::UnixTime>,
    pub key: LimitKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<UpstreamApi>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct DiscardedAgent {
    pub space: SpaceName,
    pub executions: Vec<ExecutionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<crate::model::QueueEntry>,
}

impl DiscardedAgent {
    pub fn is_empty(&self) -> bool {
        self.executions.is_empty() && self.launch.is_none()
    }
}
