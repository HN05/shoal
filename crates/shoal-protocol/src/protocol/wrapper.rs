//! The execution wrapper's messages: reattachment, execution events and
//! the daemon's controls.
use crate::agent_ends::EndCause;
use crate::model::Protection;
use crate::processes::Identity;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use std::collections::BTreeMap;

/// The first protocol whose wrappers read [`Control::RestoreWaits`].
pub const RESTORE_WAITS: u32 = 174;

/// The first protocol whose wrappers restore their agent under the
/// narrowing a [`Control::Resume`] gives.
pub const RESUME_NARROWING: u32 = 241;

/// A wrapper's request to restore its execution connection after the daemon
/// went away. Daemons accept it at every protocol version, so that wrappers
/// of older releases reattach after an upgrade. Add fields only with
/// defaults, and keep the execution events and controls such a wrapper
/// understands.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Reattach {
    pub execution: ExecutionId,
    pub wrapper: Identity,
    pub child: Option<Identity>,
    pub group_id: u32,
    pub scope_token: crate::scope_tokens::ScopeToken,
    /// Transient agent metadata the daemon lost with its memory.
    #[serde(default)]
    pub agent: Option<crate::agent::Agent>,
    #[serde(default, skip_serializing_if = "crate::agent::ModelChoice::is_empty")]
    pub model: crate::agent::ModelChoice,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::config::modes::ModeName>,
    /// The permissions `--permission` gives the agent, whatever the mode's.
    #[serde(
        default,
        skip_serializing_if = "crate::config::permissions::PermissionsConfig::is_empty"
    )]
    pub narrowing: crate::config::permissions::PermissionsConfig,
    #[serde(default)]
    pub recover: bool,
    /// How long the command has run, keeping the overload stop order.
    #[serde(default)]
    pub running_ms: u64,
    /// Set while the wrapper waits to restore an agent that protection
    /// stopped; `child` and `group_id` then name the stopped child.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub awaiting_restore: Option<AwaitingRestore>,
    /// Set from a demo's report that its child exited until the next run
    /// registers; `child` and `group_id` name the exited child, which the
    /// daemon may already have forgotten.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub between_runs: bool,
    /// The wrapper's terminal reads [`Control::ProgramStatus`] reports.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reports_status: bool,
}

/// The stop a reattaching wrapper waits to restore its agent after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum AwaitingRestore {
    Protection(Protection),
    /// The stop as a wrapper from before typed causes names it, by the
    /// text of its cause and of what wakes it. #4301 removes it.
    Text {
        reason: String,
        resumes_when: String,
    },
}

/// Wrapper → daemon messages after an
/// [`ExecutionMethod::Execute`](super::ExecutionMethod::Execute) response.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExecutionEvent {
    Started {
        child: Option<Identity>,
        group_id: u32,
        /// The child restores a saved agent, which leaves the workspace's
        /// other last sessions; a new agent replaces them.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        restored: bool,
        /// The executions whose saved agents and stopped commands the child
        /// restores, which the daemon forgets as it records the start.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        restored_from: Vec<ExecutionId>,
        /// The terminal the child runs in reads the Program Status
        /// Protocol, so the wrapper writes the [`Control::ProgramStatus`]
        /// reports it receives there.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        reports_status: bool,
    },
    Finished {
        exit_code: i32,
        /// The wrapper's own failure, which ended the execution with exit
        /// code 1 before or after its command ran; none when the command's
        /// exit ended it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        /// What the scope the command ran in recorded of its memory, where
        /// it ran in one of its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        memory: Option<ScopeMemory>,
    },
    Paused {
        /// What the scope of the paused agent's command recorded of its
        /// memory since it started or was last restored, where it ran in
        /// one of its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        memory: Option<ScopeMemory>,
        /// The signal that ended the session the agent ran in, when one
        /// paused it rather than the daemon.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ended: Option<crate::agent_ends::SessionEnd>,
        /// The variables of the agent's terminal host, which a restore the
        /// agent queue starts runs with. The daemon answers
        /// [`Control::Saved`] once it saved the agent.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        environment: BTreeMap<String, String>,
    },
    /// The session the wrapper waited in to restore its agent ended, which
    /// leaves the restore to the agent queue, started with `environment`.
    /// The daemon answers [`Control::Saved`].
    WaitEnded {
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        environment: BTreeMap<String, String>,
    },
    /// A pause stopped the command `argv`, which `shoal resume` reports
    /// instead of running it again. The daemon answers
    /// [`Control::CommandKept`] once it kept it, or [`Control::CommandNotKept`],
    /// and the wrapper sends it again after a reattach until then: the
    /// daemon keeps a `report` once.
    CommandStopped {
        argv: Vec<String>,
        report: shoal_ids::report_ids::ReportId,
    },
    /// The user woke the agent whose restore the wrapper waits for: start
    /// that restore now, whatever the limits. Ignored while no restore of it
    /// waits.
    Wake,
    /// The child exited and the wrapper starts another, as a demo's does,
    /// once the daemon answers [`Control::ChildReleased`].
    ChildExited,
    /// The wrapper continues from the installed binary, which an upgrade put
    /// in place of its own, and registers again from `origin`, the place it
    /// runs in. It does so only between a [`Control::Resume`] that allows it
    /// and its next child's start. The daemon answers
    /// [`Control::Registered`], or a stop.
    Register {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<Box<crate::sessions::Origin>>,
    },
}

/// What the scope a tracked command ran in recorded of its memory, over
/// every run of it, as a demo's restarts make.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScopeMemory {
    /// How many of its processes the kernel's OOM killer killed.
    pub oom_kills: u64,
    /// The most memory it held that reclaim could not free, with what it
    /// swapped out, in bytes, as the wrapper read it.
    pub peak: u64,
}

impl ScopeMemory {
    /// What `self` and `other`, the records of two runs, recorded together.
    pub fn and(self, other: Self) -> Self {
        Self {
            oom_kills: self.oom_kills.saturating_add(other.oom_kills),
            peak: self.peak.max(other.peak),
        }
    }
}

/// Daemon → wrapper messages during an execution.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Control {
    Started,
    /// The daemon is still recording the child's start, which
    /// [`Control::Started`] acknowledges once it has.
    Keepalive,
    /// Stop without saving anything to resume, for `cause` when the daemon
    /// gives one.
    Stop {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<EndCause>,
        /// The cause's text, for wrappers from before typed causes, which
        /// take a stop without it for their command's own exit. New
        /// wrappers ignore it; #4301 removes it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        /// The workspace is being removed; its removal record keeps the agent
        /// whose restore this cancels.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        removed: bool,
        /// As for [`Control::Pause`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        keep_place: bool,
    },
    /// Stop and save what `shoal resume` restores.
    Pause {
        cause: EndCause,
        /// The cause as text, which wrappers an upgrade left running show.
        /// #4301 removes it.
        reason: String,
        /// The workspace is being removed; its removal record keeps the session.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        removed: bool,
        /// The system is shutting down, which may end the wrapper before its
        /// command: save the session first, as a signal ending it does.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        shutdown: bool,
        /// The agent continues in the place it ran in, which a wrapper whose
        /// place ends with it keeps for the agent's rerun. Older wrappers
        /// end the place.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        keep_place: bool,
    },
    /// Stop for protection, which restores the agent once what its cause
    /// waits for comes when `recover`.
    OverloadStop {
        recover: bool,
        protection: Protection,
        /// The cause as text, which wrappers an upgrade left running show.
        /// #4301 removes it.
        reason: String,
    },
    Resume {
        ports: Vec<crate::model::PortReservation>,
        /// The binary the daemon runs, which a wrapper whose own binary an
        /// upgrade replaced may continue from, since it speaks the daemon's
        /// protocol. Older daemons leave it out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        executable: Option<crate::executions::FileIdentity>,
        /// The `--permission` narrowing the agent restores under in place of
        /// the one it ran with, which only wrappers of [`RESUME_NARROWING`]
        /// and later read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        narrowing: Option<crate::config::permissions::PermissionsConfig>,
        /// The agent as the daemon saved it, which the wrapper restores; none
        /// when it saved none, which restores it as its launch resolved.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        saved: Option<Box<crate::executions::LastSession>>,
    },
    Finished {
        complete: bool,
    },
    /// The daemon saved the paused agent, which `restorer` brings back
    /// besides `shoal resume`: the wrapper waits to restore it only when it
    /// names the wrapper.
    Saved {
        restorer: crate::executions::Restorer,
    },
    /// The daemon kept the stopped command for `shoal resume`.
    CommandKept,
    /// The daemon could not keep the stopped command, for `error`.
    CommandNotKept {
        error: String,
    },
    /// What the exited child left is stopped and the worktree is still the
    /// recorded one, so the wrapper may start its next run.
    ChildReleased,
    /// The daemon is shutting down; keep the command running and reattach.
    Detach,
    /// The plan of an execution whose wrapper registered again.
    Registered {
        plan: Box<crate::model::ExecutionPlan>,
    },
    /// The waiting restore also waits until the stopped agent's remaining
    /// processes exit, which `issue` names. Only wrappers of
    /// [`RESTORE_WAITS`] and later read it.
    RestoreWaits {
        issue: String,
    },
    /// The space's status changed, for a wrapper whose terminal reads the
    /// Program Status Protocol. Only wrappers that say they report it
    /// receive it.
    ProgramStatus {
        status: crate::program_status::ProgramStatus,
    },
}

impl Control {
    /// A stop for `cause`, when the daemon gives one, with the text that
    /// wrappers from before typed causes read.
    pub fn stop(cause: Option<EndCause>, removed: bool, keep_place: bool) -> Self {
        Self::Stop {
            reason: cause.as_ref().map(ToString::to_string),
            cause,
            removed,
            keep_place,
        }
    }
}
