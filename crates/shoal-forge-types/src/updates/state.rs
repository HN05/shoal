use shoal_states::states;

use crate::{
    ci::JobState,
    items::{
        item::ItemState,
        link::{ItemKind, LinkKind},
    },
};

states!(
    SnapshotKind {
        Issue => "issue",
        Pr => "pr",
        Run => "run",
        Branch => "branch",
    }
);

states!(
    SnapshotState {
        Open => "open",
        Closed => "closed",
        Merged => "merged",
        Waiting => "waiting",
        Running => "running",
        Failed => "failed",
        Finished => "finished",
        Cancelled => "cancelled",
    }
);

impl From<ItemKind> for SnapshotKind {
    fn from(kind: ItemKind) -> Self {
        match kind {
            ItemKind::Issue => Self::Issue,
            ItemKind::Pr => Self::Pr,
        }
    }
}

impl From<LinkKind> for SnapshotKind {
    fn from(kind: LinkKind) -> Self {
        kind.item().map_or(Self::Run, Self::from)
    }
}

impl From<ItemState> for SnapshotState {
    fn from(state: ItemState) -> Self {
        match state {
            ItemState::Open => Self::Open,
            ItemState::Closed => Self::Closed,
            ItemState::Merged => Self::Merged,
        }
    }
}

impl From<JobState> for SnapshotState {
    fn from(state: JobState) -> Self {
        match state {
            JobState::Waiting => Self::Waiting,
            JobState::Running => Self::Running,
            JobState::Failed => Self::Failed,
            JobState::Finished => Self::Finished,
            JobState::Cancelled => Self::Cancelled,
        }
    }
}
