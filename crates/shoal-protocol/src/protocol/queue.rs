use crate::space_names::SpaceSelector;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;

use super::{Forwarding, Lifetime, Target};

/// Requests about the agent queue under `max_heavy_agents`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueueMethod {
    /// Queue the worker of the ready `workspace`, resolving `launch` under
    /// the workspace's settings. It waits for `blockers` and links `pr` as
    /// it starts. The daemon starts it detached once the queue admits it.
    /// Answers with the entry.
    QueueAgent {
        workspace: SpaceSelector,
        launch: Box<super::operations::LaunchRequest>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        blockers: Vec<crate::progress::Blocker>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pr: Option<crate::forge::items::reference::ItemInput>,
    },
    /// This machine's queue.
    ListQueue,
    /// Every joined machine's queue, each machine's read through the hub,
    /// with those that cannot answer at once listed as unreachable.
    ListQueueEverywhere,
    /// The plan a queued start runs.
    QueuedPlan { entry: QueueEntryId },
    /// Open the space of the starting launch `entry` for the agent its
    /// caller runs there now, as admission would for a queued agent. A
    /// workspace must still be ready, with its verified worktree. Answers
    /// with the plan, as [`Self::QueuedPlan`].
    OpenStart { entry: QueueEntryId },
    /// Cancel a waiting entry, named by ID, of this machine's queue or of
    /// the joined machine `machine`'s; a cancelled restore leaves its agent
    /// stopped.
    QueueRemove {
        entry: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MemberId>,
    },
    /// Start a waiting entry, named by ID, of this machine's queue or of the
    /// joined machine `machine`'s, now, regardless of the limits; with
    /// `here`, a launch of this machine's that the caller starts in its own
    /// process, which holds its slot.
    QueueStart {
        entry: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        here: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MemberId>,
    },
    /// Start the launch `entry`, which the caller held while its workspace
    /// was prepared, in the caller: at once when its start asked for that,
    /// else when the limits admit it now. One they do not admit stays
    /// waiting for the queue, which starts it once the caller lets go.
    /// Answers with the entry, starting or waiting.
    QueueClaim { entry: QueueEntryId },
    /// The workspace a launch that left the queue started its agent in,
    /// while the daemon still knows it.
    StartedLaunch { entry: QueueEntryId },
    /// Keep a starting entry's slot while the connection stays open.
    QueueHold { entry: QueueEntryId },
    /// Record the workspace a starting entry opened, or the existing one a
    /// waiting launch opens, or the chat a launch starts its agent in.
    QueueAttach {
        entry: QueueEntryId,
        space: SpaceSelector,
    },
    /// End a starting entry that could not start its agent; a launch in a
    /// recorded space stays there as a failed entry. `code` is that of the
    /// daemon's refusal that failed the start, by which the daemon tells a
    /// passing failure, which the entry waits out, from one that ends it.
    QueueFail {
        entry: QueueEntryId,
        error: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<super::ErrorCode>,
    },
    /// Queue the failed launch `entry` again exactly as it was, and start
    /// it as `start` says. Answers with the entry as it waits or starts.
    QueueRetry {
        entry: QueueEntryId,
        #[serde(default, skip_serializing_if = "RetryStart::is_queued")]
        start: RetryStart,
    },
    /// Long-lived: admit a run of the `shoal run` command `command` in
    /// `space`, at the memory its earlier runs estimate, which it holds
    /// until the connection ends. The daemon answers, then sends
    /// [`AdmissionFrame`](crate::runs::AdmissionFrame)s and reads
    /// [`RunReport`](crate::runs::RunReport)s. `now` admits it at once,
    /// whatever the limits.
    AdmitCommand {
        space: SpaceSelector,
        command: crate::runs::CommandKey,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        now: bool,
        #[serde(default)]
        admit_as: crate::runs::AdmitAs,
    },
    /// Set `priority` on the space, which ranks its queued work; a scoped
    /// caller gives at most its own space's.
    SetPriority {
        space: SpaceSelector,
        priority: shoal_schedule::priority::Priority,
    },
    /// Take the start of `space` out of the hub's pool while it still
    /// waits there; refused once a machine claimed it.
    CancelPooled { space: SpaceSelector },
    /// Claim the CI job of `space`, which waits in the hub's pool, for this
    /// machine, and start it now, regardless of the limits.
    StartPooled { space: SpaceId },
    /// Grant the start of `space`, while it waits in the hub's pool, to the
    /// machine `machine` names, else to the one the hub's placement policy
    /// picks, which records it and starts its agent at once, regardless of
    /// the limits. Refused once a machine claimed it, and where that
    /// machine cannot be reached.
    GrantPooled {
        space: SpaceSelector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<crate::hub::MachineSelector>,
    },
}

/// How a failed launch queued again starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RetryStart {
    /// As the queue admits it.
    #[default]
    Queued,
    /// At once, regardless of the limits, which a scoped caller does as its
    /// `skip_queue` permission allows.
    Now,
    /// In the caller, which holds it: the queue keeps it out of admission
    /// meanwhile.
    Here,
}

impl RetryStart {
    pub fn is_queued(&self) -> bool {
        *self == Self::Queued
    }
}

impl QueueMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::QueueHold { .. } => Lifetime::Resumed,
            Self::QueueAgent { .. }
            | Self::ListQueue
            | Self::ListQueueEverywhere
            | Self::QueuedPlan { .. }
            | Self::OpenStart { .. }
            | Self::QueueRemove { .. }
            | Self::QueueStart { .. }
            | Self::QueueClaim { .. }
            | Self::StartedLaunch { .. }
            | Self::QueueAttach { .. }
            | Self::QueueFail { .. }
            | Self::QueueRetry { .. }
            | Self::SetPriority { .. }
            | Self::CancelPooled { .. }
            | Self::StartPooled { .. }
            | Self::GrantPooled { .. } => Lifetime::Reply,
            Self::AdmitCommand { .. } => Lifetime::Open,
        }
    }
}

impl QueueMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ListQueue | Self::ListQueueEverywhere | Self::QueuedPlan { .. } => true,
            Self::QueueAgent { .. }
            | Self::OpenStart { .. }
            | Self::QueueRemove { .. }
            | Self::QueueStart { .. }
            | Self::QueueClaim { .. }
            | Self::StartedLaunch { .. }
            | Self::QueueHold { .. }
            | Self::QueueAttach { .. }
            | Self::QueueFail { .. }
            | Self::QueueRetry { .. }
            | Self::SetPriority { .. }
            | Self::CancelPooled { .. }
            | Self::StartPooled { .. }
            | Self::GrantPooled { .. }
            | Self::AdmitCommand { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::ListQueue | Self::ListQueueEverywhere | Self::QueuedPlan { .. } => true,
            Self::QueueAgent { .. }
            | Self::OpenStart { .. }
            | Self::QueueRemove { .. }
            | Self::QueueStart { .. }
            | Self::QueueClaim { .. }
            | Self::StartedLaunch { .. }
            | Self::QueueHold { .. }
            | Self::QueueAttach { .. }
            | Self::QueueFail { .. }
            | Self::QueueRetry { .. }
            | Self::SetPriority { .. }
            | Self::CancelPooled { .. }
            | Self::StartPooled { .. }
            | Self::GrantPooled { .. }
            | Self::AdmitCommand { .. } => false,
        }
    }
}

impl QueueMethod {
    /// The other machine whose queue holds the entry the request names, as
    /// its caller named it.
    pub fn entry_machine(&self) -> Option<&MemberId> {
        match self {
            Self::QueueRemove { machine, .. } | Self::QueueStart { machine, .. } => {
                machine.as_ref()
            }
            Self::QueueAgent { .. }
            | Self::ListQueue
            | Self::ListQueueEverywhere
            | Self::QueuedPlan { .. }
            | Self::OpenStart { .. }
            | Self::QueueClaim { .. }
            | Self::StartedLaunch { .. }
            | Self::QueueHold { .. }
            | Self::QueueAttach { .. }
            | Self::QueueFail { .. }
            | Self::QueueRetry { .. }
            | Self::AdmitCommand { .. }
            | Self::SetPriority { .. }
            | Self::CancelPooled { .. }
            | Self::StartPooled { .. }
            | Self::GrantPooled { .. } => None,
        }
    }

    /// The request as the machine whose queue holds its entry handles it,
    /// naming no machine.
    pub fn on_entry_machine(mut self) -> Self {
        if let Self::QueueRemove { machine, .. } | Self::QueueStart { machine, .. } = &mut self {
            *machine = None;
        }
        self
    }
}

impl QueueMethod {
    /// A space's priority goes to its machine. Another machine lists its
    /// queue, and starts or cancels its entry, for the caller that names
    /// that machine; its entry's other requests stay with the caller, whose
    /// process holds them. The listing of every machine asks each one
    /// itself.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::SetPriority { .. }
            | Self::CancelPooled { .. }
            | Self::GrantPooled { .. }
            | Self::ListQueue
            | Self::QueueRemove { .. }
            | Self::QueueStart { .. } => Forwarding::Online,
            Self::QueueAgent { .. }
            | Self::ListQueueEverywhere
            | Self::QueuedPlan { .. }
            | Self::OpenStart { .. }
            | Self::QueueClaim { .. }
            | Self::StartedLaunch { .. }
            | Self::QueueHold { .. }
            | Self::QueueAttach { .. }
            | Self::QueueFail { .. }
            | Self::QueueRetry { .. }
            | Self::StartPooled { .. }
            | Self::AdmitCommand { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::QueueAgent { workspace, .. } => Some(Target::Space(workspace)),
            Self::SetPriority { space, .. }
            | Self::CancelPooled { space }
            | Self::GrantPooled { space, .. }
            | Self::AdmitCommand { space, .. } => Some(Target::Space(space)),
            // It names the space its entry's start opened.
            Self::QueueAttach { .. }
            | Self::ListQueue
            | Self::ListQueueEverywhere
            | Self::QueuedPlan { .. }
            | Self::OpenStart { .. }
            | Self::QueueRemove { .. }
            | Self::QueueStart { .. }
            | Self::QueueClaim { .. }
            | Self::StartedLaunch { .. }
            | Self::QueueHold { .. }
            | Self::QueueFail { .. }
            | Self::QueueRetry { .. }
            | Self::StartPooled { .. } => None,
        }
    }
}
