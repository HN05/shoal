use crate::space_names::SpaceSelector;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_ids::queue_entry_ids::QueueEntryId;

use super::{Forwarding, Lifetime, Target};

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
    ListQueue,
    /// Every joined machine's queue, each machine's read through the hub,
    /// with those that cannot answer at once listed as unreachable.
    ListQueueEverywhere,
    ListMachineQueue(crate::hub::Location),
    QueuedPlan {
        entry: QueueEntryId,
    },
    /// What `selector` names among the waiting work the caller reaches on
    /// every joined machine: a start in the hub's pool by its space, an
    /// entry by its ID, else a space's entry. A space's agent launch or
    /// restore comes before its other entries, and several other entries
    /// are refused as ambiguous. Answers with [`super::Body::QueueTarget`].
    QueueTarget {
        selector: String,
    },
    /// Open the space of the starting launch `entry` for the agent its
    /// caller runs there now, as admission would for a queued agent. A
    /// workspace must still be ready, with its verified worktree. Answers
    /// with the plan, as [`Self::QueuedPlan`].
    OpenStart {
        entry: QueueEntryId,
    },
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
    QueueClaim {
        entry: QueueEntryId,
    },
    StartedLaunch {
        entry: QueueEntryId,
    },
    /// Long-lived: carry out, in `place`, the queued restore of the agent
    /// that ran there as `execution`, which a terminal that restored the
    /// place resumed Shoal to ask for. The daemon answers once admission
    /// starts the restore, which the caller then runs, or when it restores
    /// no agent there.
    RestoreHere {
        execution: shoal_ids::execution_ids::ExecutionId,
        place: crate::sessions::Origin,
    },
    /// Return the starting restore `entry`, whose start found that a
    /// terminal restores the place its agent ran in, to the queue, held a
    /// short while for that place to carry it out as [`Self::RestoreHere`]
    /// asks.
    AwaitPlace {
        entry: QueueEntryId,
    },
    /// Keep a starting entry's slot while the connection stays open.
    QueueHold {
        entry: QueueEntryId,
    },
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
    /// whatever the limits. `configured` says what a configured command
    /// runs as.
    AdmitCommand {
        space: SpaceSelector,
        command: crate::runs::CommandKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        configured: Option<crate::runs::Configured>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        now: bool,
        #[serde(default)]
        admit_as: crate::runs::AdmitAs,
        /// When the command first asked, which its place in the queue goes
        /// by however often it runs or asks again; none from a wrapper
        /// older than this field, until #6668.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        arrived_at: Option<crate::time::UnixTime>,
    },
    /// Start a runner that runs `run` in `space` as `AdmitCommand`
    /// admits it, apart from the caller's process tree, where the caller is
    /// a process of an agent. Answers with
    /// [`Handing`](crate::handed_runs::Handing).
    HandRun {
        space: SpaceSelector,
        run: Box<crate::handed_runs::HandedRun>,
    },
    /// Long-lived: follow `run` until it ends, answering then with its
    /// [`RunEnd`](crate::handed_runs::RunEnd). Closing the connection
    /// first cancels the run, unless Shoal stopped the caller's agent.
    FollowRun {
        run: shoal_ids::run_ids::RunId,
    },
    /// From the runner of `run`: the run ended with `result`.
    EndRun {
        run: shoal_ids::run_ids::RunId,
        result: crate::handed_runs::RunResult,
    },
    /// Take the start of `space` out of the hub's pool while it still
    /// waits there; refused once a machine claimed it.
    CancelPooled {
        space: SpaceSelector,
    },
    /// Whether `space`, which a launch of another machine waits for, is
    /// done: a workspace while its completion holds at its current HEAD,
    /// which only its own machine reads. Answers with
    /// [`super::Body::BlockerDone`].
    BlockerDone {
        space: SpaceSelector,
    },
    /// Grant the start or CI job of `space`, while it waits in the hub's
    /// pool, to the machine `machine` names, else to the one the hub's
    /// placement policy picks among those that take it, which records it
    /// and starts its agent or job at once, regardless of the limits.
    /// Refused once a machine claimed it, and where that machine cannot be
    /// reached or does not take it.
    GrantPooled {
        space: SpaceSelector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<crate::hub::MachineSelector>,
    },
}

/// How a space's machine answers [`QueueMethod::BlockerDone`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlockerDone {
    pub done: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RetryStart {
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
            Self::QueueHold { .. } | Self::RestoreHere { .. } => Lifetime::Resumed,
            Self::QueueAgent { .. }
            | Self::ListQueue
            | Self::ListMachineQueue(_)
            | Self::ListQueueEverywhere
            | Self::QueuedPlan { .. }
            | Self::QueueTarget { .. }
            | Self::OpenStart { .. }
            | Self::QueueRemove { .. }
            | Self::QueueStart { .. }
            | Self::QueueClaim { .. }
            | Self::StartedLaunch { .. }
            | Self::AwaitPlace { .. }
            | Self::QueueAttach { .. }
            | Self::QueueFail { .. }
            | Self::QueueRetry { .. }
            | Self::CancelPooled { .. }
            | Self::GrantPooled { .. }
            | Self::HandRun { .. }
            | Self::EndRun { .. }
            | Self::BlockerDone { .. } => Lifetime::Reply,
            Self::AdmitCommand { .. } | Self::FollowRun { .. } => Lifetime::Open,
        }
    }
}

impl QueueMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ListQueue
            | Self::ListMachineQueue(_)
            | Self::ListQueueEverywhere
            | Self::QueuedPlan { .. }
            | Self::QueueTarget { .. }
            | Self::BlockerDone { .. } => true,
            Self::QueueAgent { .. }
            | Self::OpenStart { .. }
            | Self::QueueRemove { .. }
            | Self::QueueStart { .. }
            | Self::QueueClaim { .. }
            | Self::StartedLaunch { .. }
            | Self::QueueHold { .. }
            | Self::RestoreHere { .. }
            | Self::AwaitPlace { .. }
            | Self::QueueAttach { .. }
            | Self::QueueFail { .. }
            | Self::QueueRetry { .. }
            | Self::CancelPooled { .. }
            | Self::GrantPooled { .. }
            | Self::HandRun { .. }
            | Self::FollowRun { .. }
            | Self::EndRun { .. }
            | Self::AdmitCommand { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::ListQueue
            | Self::ListMachineQueue(_)
            | Self::ListQueueEverywhere
            | Self::QueuedPlan { .. }
            | Self::QueueTarget { .. }
            | Self::BlockerDone { .. } => true,
            Self::QueueAgent { .. }
            | Self::OpenStart { .. }
            | Self::QueueRemove { .. }
            | Self::QueueStart { .. }
            | Self::QueueClaim { .. }
            | Self::StartedLaunch { .. }
            | Self::QueueHold { .. }
            | Self::RestoreHere { .. }
            | Self::AwaitPlace { .. }
            | Self::QueueAttach { .. }
            | Self::QueueFail { .. }
            | Self::QueueRetry { .. }
            | Self::CancelPooled { .. }
            | Self::GrantPooled { .. }
            | Self::HandRun { .. }
            | Self::FollowRun { .. }
            | Self::EndRun { .. }
            | Self::AdmitCommand { .. } => false,
        }
    }
}

impl QueueMethod {
    pub fn entry_machine(&self) -> Option<&MemberId> {
        match self {
            Self::QueueRemove { machine, .. } | Self::QueueStart { machine, .. } => {
                machine.as_ref()
            }
            Self::QueueAgent { .. }
            | Self::ListQueue
            | Self::ListMachineQueue(_)
            | Self::ListQueueEverywhere
            | Self::QueuedPlan { .. }
            | Self::QueueTarget { .. }
            | Self::OpenStart { .. }
            | Self::QueueClaim { .. }
            | Self::StartedLaunch { .. }
            | Self::QueueHold { .. }
            | Self::RestoreHere { .. }
            | Self::AwaitPlace { .. }
            | Self::QueueAttach { .. }
            | Self::QueueFail { .. }
            | Self::QueueRetry { .. }
            | Self::AdmitCommand { .. }
            | Self::HandRun { .. }
            | Self::FollowRun { .. }
            | Self::EndRun { .. }
            | Self::CancelPooled { .. }
            | Self::GrantPooled { .. }
            | Self::BlockerDone { .. } => None,
        }
    }

    pub fn on_entry_machine(mut self) -> Self {
        if let Self::QueueRemove { machine, .. } | Self::QueueStart { machine, .. } = &mut self {
            *machine = None;
        }
        self
    }
}

impl QueueMethod {
    /// Another machine lists its queue and starts or cancels its entry for the caller that names
    /// that machine; its entry's other requests stay with the caller, whose
    /// process holds them. The listing of every machine asks each one
    /// itself.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::CancelPooled { .. }
            | Self::GrantPooled { .. }
            | Self::BlockerDone { .. }
            | Self::ListQueue
            | Self::ListMachineQueue(crate::hub::Location::Here)
            | Self::QueueRemove { .. }
            | Self::QueueStart { .. } => Forwarding::Online,
            Self::QueueAgent { .. }
            | Self::ListMachineQueue(crate::hub::Location::Other(_))
            | Self::ListQueueEverywhere
            | Self::QueuedPlan { .. }
            | Self::QueueTarget { .. }
            | Self::OpenStart { .. }
            | Self::QueueClaim { .. }
            | Self::StartedLaunch { .. }
            | Self::QueueHold { .. }
            | Self::RestoreHere { .. }
            | Self::AwaitPlace { .. }
            | Self::QueueAttach { .. }
            | Self::QueueFail { .. }
            | Self::QueueRetry { .. }
            | Self::HandRun { .. }
            | Self::FollowRun { .. }
            | Self::EndRun { .. }
            | Self::AdmitCommand { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::QueueAgent { workspace, .. } => Some(Target::Space(workspace)),
            Self::CancelPooled { space }
            | Self::GrantPooled { space, .. }
            | Self::BlockerDone { space }
            | Self::AdmitCommand { space, .. }
            | Self::HandRun { space, .. } => Some(Target::Space(space)),
            // It names the space its entry's start opened.
            Self::QueueAttach { .. }
            | Self::ListQueue
            | Self::ListMachineQueue(_)
            | Self::ListQueueEverywhere
            | Self::QueuedPlan { .. }
            | Self::QueueTarget { .. }
            | Self::OpenStart { .. }
            | Self::QueueRemove { .. }
            | Self::QueueStart { .. }
            | Self::QueueClaim { .. }
            | Self::StartedLaunch { .. }
            | Self::QueueHold { .. }
            | Self::RestoreHere { .. }
            | Self::AwaitPlace { .. }
            | Self::QueueFail { .. }
            | Self::QueueRetry { .. }
            | Self::FollowRun { .. }
            | Self::EndRun { .. } => None,
        }
    }
}
