use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Lifetime, Target};
use crate::space_names::SpaceSelector;
use crate::{executions::ExecutionKind, processes::Identity};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "a request, sent and read once, as large as its operation"
)]
pub enum ExecutionMethod {
    /// Long-lived: the connection stays open for the execution's lifetime.
    /// `agent` names the agent the command runs, whose exit the user is told about.
    Execute {
        space: SpaceSelector,
        /// The worktree it runs in, which `space` reaches through its
        /// access; without one, the worktree `space` works in.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worktree: Option<shoal_ids::worktree_ids::WorktreeId>,
        wrapper: Identity,
        kind: ExecutionKind,
        #[serde(default)]
        agent: Option<crate::agent::Agent>,
        #[serde(default, skip_serializing_if = "crate::agent::ModelChoice::is_empty")]
        model: crate::agent::ModelChoice,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<crate::config::modes::ModeName>,
        #[serde(
            default,
            skip_serializing_if = "crate::config::permissions::PermissionsConfig::is_empty"
        )]
        narrowing: crate::config::permissions::PermissionsConfig,
        /// The agent begins a new session, so its space's watches restart
        /// from what its items hold now.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        new_session: Option<crate::executions::NewSession>,
        #[serde(default)]
        recover: bool,
        /// What made a restore its wrapper runs in the caller's terminal,
        /// which counts as the user's interaction with the agent when
        /// manual and unscoped.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<crate::launches::LaunchSource>,
        /// It runs a CI job the daemon's runner claimed, whose wrapper
        /// reports the signals that stop it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        job: bool,
        /// The job runs under a jobserver its wrapper holds, whose tokens
        /// the daemon grants with [`Control::Grant`](super::Control::Grant).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        jobserver: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        shoal_run: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cache_claim: Option<shoal_ids::cache_claim_ids::CacheClaimId>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        publish: bool,
        /// The wrapper keeps its command running when the daemon goes away
        /// and returns with [`Reattachment::Reattach`](super::Reattachment::Reattach).
        #[serde(default)]
        reattach: bool,
        #[serde(default)]
        queue_entry: Option<shoal_ids::queue_entry_ids::QueueEntryId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        demo: Option<Box<crate::demos::Launch>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<Box<crate::sessions::Origin>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        merge: Option<Box<crate::model::MergeOptions>>,
    },
    CheckMerge,
    /// `signal` ends the session of the caller's execution, whose wrapper
    /// stops its command once the daemon answers, after the daemon ended
    /// what the command runs elsewhere, such as a CI job's run on its forge.
    SessionSignalled {
        signal: SessionSignal,
    },
}

/// A signal that ends an execution's session, as closing its terminal,
/// logging out or shutting down sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SessionSignal {
    Hangup,
    Terminate,
}

impl std::fmt::Display for SessionSignal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Hangup => "SIGHUP",
            Self::Terminate => "SIGTERM",
        })
    }
}

impl ExecutionMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::Execute { .. } => Lifetime::Open,
            Self::CheckMerge | Self::SessionSignalled { .. } => Lifetime::Reply,
        }
    }
}

impl ExecutionMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::CheckMerge => true,
            Self::Execute { .. } | Self::SessionSignalled { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::CheckMerge => true,
            Self::Execute { .. } | Self::SessionSignalled { .. } => false,
        }
    }
}

impl ExecutionMethod {
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::Execute { .. } | Self::CheckMerge | Self::SessionSignalled { .. } => {
                Forwarding::Never
            }
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::Execute { space, .. } => Some(Target::Space(space)),
            Self::CheckMerge | Self::SessionSignalled { .. } => None,
        }
    }
}
