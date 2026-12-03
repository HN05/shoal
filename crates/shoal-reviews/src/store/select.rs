//! Which of a workspace's reviews a query names, decided over their rows.
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_refs::CommitId;

use super::records::StoredReview;
use crate::{
    agent::Agent,
    forge::items::reference::ItemRef,
    reviews::{ReviewId, ReviewTarget},
};

/// A review of a workspace as a query reads it: its ID, target and record.
pub(super) struct Row {
    pub id: ReviewId,
    pub target: ReviewTarget,
    pub record: StoredReview,
}

/// Which reviews of a subject [`latest_session`] looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reviews {
    /// Those before the review it asks for.
    Earlier,
    /// Every one, the review it asks for included.
    All,
}

/// The session that the latest of `rows`, a workspace's reviews, among
/// `which` of review `id`'s and of the same subject recorded: the review
/// that holds it, and the agent that reported it. The subject is the PR a
/// review targets, or the workspace alone.
pub(super) fn latest_session(
    rows: Vec<Row>,
    id: ReviewId,
    which: Reviews,
) -> Option<(ReviewId, Agent, AgentSessionId)> {
    let subject = pr(&rows.iter().find(|row| row.id == id)?.target).cloned();
    (rows.into_iter())
        .filter(|row| match which {
            Reviews::Earlier => row.id < id,
            Reviews::All => true,
        })
        .filter(|row| pr(&row.target) == subject.as_ref())
        .filter_map(|row| Some((row.id, row.record.reviewer?, row.record.session?)))
        .max_by_key(|(id, _, _)| *id)
}

/// The PR `target` names, none for the workspace.
fn pr(target: &ReviewTarget) -> Option<&ItemRef> {
    match target {
        ReviewTarget::Pr { url, .. } => Some(url),
        ReviewTarget::Workspace => None,
    }
}

/// Of `rows`, the IDs of the reviews of commit `head`, in their order.
pub(super) fn at_head(rows: Vec<(ReviewId, StoredReview)>, head: &CommitId) -> Vec<ReviewId> {
    (rows.into_iter())
        .filter(|(_, record)| record.head.as_ref() == Some(head))
        .map(|(id, _)| id)
        .collect()
}

#[cfg(test)]
mod tests;
