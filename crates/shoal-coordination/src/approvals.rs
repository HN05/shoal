//! A decision authorizes a cooperative allocation and never reserves capacity.
#[cfg(any(test, feature = "test-support"))]
mod before_dispatch;
mod delivery;
pub mod gated;
mod grants;
mod moved;
mod notices;
pub mod proposals;
mod released;
pub mod routing;
pub mod row;
pub mod store;
pub mod text;

pub use row::{active_in_repository, shown, shown_keys};
pub use shoal_daemon_base::approval_requests::{ApprovalRequestExt, ReasonRequired};
pub use shoal_protocol::approvals::{
    ActionSpecification, ApprovalRequest, DecisionStatus, GateStep, HoldSpecification, MERGE,
    MergeSpecification, Passage, Released, Specification, Target, Undecided, UnmergeSpecification,
};
pub use store::{
    by_key, by_number, drop_worktree_requests, known, list_of_space, oldest_for_user,
    pending_count, release_decided_by, renumber, renumber_reserved, waits_for_decision,
};
pub use store::{check, current, release, request_action, retire};

pub fn request_interest(id: &shoal_ids::space_ids::SpaceId) -> shoal_store::watches::Interest {
    shoal_store::watches::Interest::in_space::<row::RequestKind>(id)
}

#[cfg(test)]
mod tests;
