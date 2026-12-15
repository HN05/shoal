use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::{
    approvals::ApprovalRequest,
    demos::Running,
    hub::directory::Listed,
    list_status::ListStatus,
    model::{CheckoutSync, QueueEntry, ReviewMark, Space, UntrackedWorktree, Workspace},
    threads::Thread,
};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    Thread {
        thread: Box<Thread>,
    },
    Approval {
        request: ApprovalRequest,
    },
    NeedsInput {
        workspace: Workspace,
    },
    Failed {
        workspace: Workspace,
    },
    StartFailed {
        entry: QueueEntry,
        space: SpaceId,
        number: SpaceNumber,
    },
    Blocked {
        workspace: Workspace,
    },
    Asleep {
        workspace: Workspace,
    },
    Ready {
        workspace: Workspace,
        mark: ReviewMark,
    },
    ChatNeedsInput {
        chat: Space,
    },
    ChatBlocked {
        chat: Space,
    },
    ChatAsleep {
        chat: Space,
    },
    ChatReady {
        chat: Space,
        mark: ReviewMark,
    },
    ChatDone {
        chat: Space,
    },
    Demo {
        demo: Running,
    },
    Untracked {
        worktree: UntrackedWorktree,
    },
    Disk {
        message: String,
    },
    Cleanup {
        error: String,
    },
    SyncFailed {
        sync: CheckoutSync,
    },
    Elsewhere {
        space: Listed,
        need: Need,
    },
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[expect(clippy::large_enum_variant, reason = "an inbox holds a few items")]
pub enum Need {
    Thread(Box<Thread>),
    Approval(ApprovalRequest),
    Status(ListStatus),
}
