use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;
use shoal_selectors::Selector;

use super::records::StoredReview;
use crate::{
    agent::Agent,
    forge::items::reference::ItemRef,
    reviews::{ReviewId, ReviewState, ReviewTarget},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReviewerRow {
    pub id: ReviewId,
    pub selector: Selector,
    /// The first review of its series, itself for a review of a whole change.
    pub lead: ReviewId,
    pub reviewer: SpaceId,
    pub agent: Agent,
    pub target: ReviewTarget,
    pub state: ReviewState,
    pub head: Option<CommitId>,
    pub influenced: bool,
}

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

/// The newest reviewer among `rows`, which come newest first, whose newest
/// review is by `agent` where the request names one: a reviewer that switched
/// away from an agent no longer runs it.
pub(crate) fn reviewer_of<'a>(
    rows: &'a [ReviewerRow],
    agent: Option<&Agent>,
    pull: Option<&ItemRef>,
) -> Option<&'a ReviewerRow> {
    let newest = |of: &ReviewerRow| rows.iter().find(|row| row.reviewer == of.reviewer);
    let runs =
        |row: &ReviewerRow, agent: &Agent| newest(row).is_some_and(|row| row.agent == *agent);
    (rows.iter())
        .filter(|row| agent.is_none_or(|agent| runs(row, agent)))
        .find(|row| pull.is_none_or(|pull| target_pull(&row.target) == Some(pull)))
}

/// The agent the reviewer `found` among `rows` starts as when it has no
/// session to wake: the one `asked` for, else its own once it finished a
/// review, else none, for the queue to choose.
pub(crate) fn resumed_agent(
    rows: &[ReviewerRow],
    found: &ReviewerRow,
    asked: Option<&Agent>,
) -> Option<Agent> {
    let reviewed = (rows.iter())
        .any(|row| row.reviewer == found.reviewer && row.state == ReviewState::Finished);
    asked.or(reviewed.then_some(&found.agent)).cloned()
}

pub(crate) fn of_pull<'a>(rows: &'a [ReviewerRow], pull: &ItemRef) -> Option<&'a ReviewerRow> {
    (rows.iter()).find(|row| target_pull(&row.target) == Some(pull))
}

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

fn target_pull(target: &ReviewTarget) -> Option<&ItemRef> {
    match target {
        ReviewTarget::Pr { url, .. } => Some(url),
        ReviewTarget::Workspace => None,
    }
}

pub(super) fn in_series(rows: Vec<(ReviewId, StoredReview)>, lead: ReviewId) -> Vec<ReviewId> {
    (rows.into_iter())
        .filter(|(_, record)| record.part.as_ref().is_some_and(|part| part.lead == lead))
        .map(|(id, _)| id)
        .collect()
}

#[cfg(test)]
mod tests;
