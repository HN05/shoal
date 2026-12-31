use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::{
    approvals::ApprovalRequest,
    demos::Running,
    hub::directory::Listed,
    list_status::ListStatus,
    model::{CheckoutSync, QueueEntry, ReviewMark, Space, UntrackedWorktree},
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
        space: Space,
    },
    Failed {
        space: Space,
    },
    StartFailed {
        entry: QueueEntry,
        space: SpaceId,
        number: SpaceNumber,
    },
    Blocked {
        space: Space,
    },
    Asleep {
        space: Space,
    },
    Ready {
        space: Space,
        mark: ReviewMark,
    },
    /// Marked done while its agent still runs. A space with a worktree shows
    /// its outcome through its PR instead.
    Done {
        space: Space,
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
