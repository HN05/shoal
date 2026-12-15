//! Which of a workspace's reviews a query names, decided over their rows.
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;
use shoal_selectors::Selector;

use super::records::StoredReview;
use crate::{
    agent::Agent,
    forge::items::reference::ItemRef,
    reviews::{ReviewId, ReviewState, ReviewTarget},
};

/// A reviewer's review as the choice of a reviewer to wake reads it: the
/// reviewer's space and agent, what the review is of, how it stands, and
/// whether anyone but the user influenced the reviewer. `lead` is the
/// first review of its series, itself for a review of a whole change, and
/// `head` the commit its request asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReviewerRow {
    pub id: ReviewId,
    pub selector: Selector,
    pub lead: ReviewId,
    pub reviewer: SpaceId,
    pub agent: Agent,
    pub target: ReviewTarget,
    pub state: ReviewState,
    pub head: Option<CommitId>,
    pub influenced: bool,
}

/// The pending review among `rows`, refused when several reviewers write
/// one; of a series a reviewer reviews commit by commit,
/// the first it has yet to submit.
pub(crate) fn pending(rows: &[ReviewerRow]) -> anyhow::Result<Option<ReviewId>> {
    let pending: Vec<&ReviewerRow> = (rows.iter())
        .filter(|row| row.state == ReviewState::Pending)
        .collect();
    let mut requests: Vec<ReviewId> = pending.iter().map(|row| row.lead).collect();
    requests.sort();
    requests.dedup();
    match requests.len() {
        0 | 1 => Ok(pending.iter().map(|row| row.id).min()),
        _ => anyhow::bail!("several reviewers are writing a review of it; name the one to cancel"),
    }
}

/// The newest of `rows`, newest first, that `agent` wrote, and for a PR
/// reviewed without a workspace, `pull`: its reviewer is the one a request
/// wakes. The reviewers of a workspace review its work whatever names it.
pub(crate) fn reviewer_of<'a>(
    rows: &'a [ReviewerRow],
    agent: &Agent,
    pull: Option<&ItemRef>,
) -> Option<&'a ReviewerRow> {
    (rows.iter())
        .filter(|row| row.agent == *agent)
        .find(|row| pull.is_none_or(|pull| target_pull(&row.target) == Some(pull)))
}

/// The newest of `rows`, newest first, of the PR `pull`, whichever agent
/// wrote it.
pub(crate) fn of_pull<'a>(rows: &'a [ReviewerRow], pull: &ItemRef) -> Option<&'a ReviewerRow> {
    (rows.iter()).find(|row| target_pull(&row.target) == Some(pull))
}

/// The spaces of the reviewers among `rows` of the PR `pull`, each once.
pub(crate) fn reviewers_of_pull(rows: &[ReviewerRow], pull: &ItemRef) -> Vec<SpaceId> {
    let mut spaces: Vec<SpaceId> = Vec::new();
    for row in rows
        .iter()
        .filter(|row| target_pull(&row.target) == Some(pull))
    {
        if !spaces.contains(&row.reviewer) {
            spaces.push(row.reviewer.clone());
        }
    }
    spaces
}

/// The PR `target` names, none for the workspace.
fn target_pull(target: &ReviewTarget) -> Option<&ItemRef> {
    match target {
        ReviewTarget::Pr { url, .. } => Some(url),
        ReviewTarget::Workspace => None,
    }
}

/// Of `rows`, the IDs of the reviews of the series review `lead` is the
/// first of, in their order; none for a review of a whole change.
pub(super) fn in_series(rows: Vec<(ReviewId, StoredReview)>, lead: ReviewId) -> Vec<ReviewId> {
    (rows.into_iter())
        .filter(|(_, record)| record.part.as_ref().is_some_and(|part| part.lead == lead))
        .map(|(id, _)| id)
        .collect()
}

#[cfg(test)]
mod tests;
