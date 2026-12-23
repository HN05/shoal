//! Which of the caller's pending reviews a submit or cancel that names no
//! workspace acts on, which the CLI and the public API decide alike.

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{reviews::Review, space_names::SpaceSelector};

/// Whether a submit that names no workspace submits the review of `here`,
/// the space it runs in: when the caller has a pending review of it, which
/// comes before the caller's only one, or when it `approves` with none
/// pending, which starts an approval of that space.
pub fn submits_here(pending: &[Review], here: &SpaceId, approves: bool) -> bool {
    let reviewed = pending.iter().any(|review| review.workspace_id == *here);
    reviewed || (approves && pending.is_empty())
}

/// The workspace of the caller's only pending review, which a cancel
/// outside every space drops there, on the machine that keeps it; none
/// without one.
pub fn only_pending(pending: &[Review]) -> Result<Option<SpaceSelector>, SeveralPending> {
    match pending {
        [] => Ok(None),
        [review] => Ok(Some(SpaceSelector::Id(review.workspace_id.clone()))),
        several => Err(SeveralPending(names(several))),
    }
}

/// A cancel outside every space found several pending reviews, of these
/// workspaces, and must name one.
#[derive(Debug)]
pub struct SeveralPending(String);

impl std::fmt::Display for SeveralPending {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "you have pending reviews of {}; name the one to cancel",
            self.0
        )
    }
}

impl std::error::Error for SeveralPending {}

fn names(reviews: &[Review]) -> String {
    (reviews.iter())
        .map(|review| format!("{} ({})", review.workspace, review.selector()))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests;
