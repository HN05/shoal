use shoal_ids::space_ids::SpaceId;

use crate::{
    git::series::SeriesCommit,
    reviews::{Review, ReviewState},
};

/// When every commit has a review, the request asks for all of them again.
pub(super) fn to_review(
    series: Vec<SeriesCommit>,
    (earlier, reviewed): (&[Review], &SpaceId),
) -> Vec<SeriesCommit> {
    let read: Vec<&Review> = (earlier.iter())
        .filter(|review| review.workspace_id == *reviewed)
        .collect();
    let unreviewed: Vec<SeriesCommit> = (series.iter())
        .filter(|commit| !was_reviewed(commit, &read))
        .cloned()
        .collect();
    match unreviewed.is_empty() {
        true => series,
        false => unreviewed,
    }
}

fn was_reviewed(commit: &SeriesCommit, earlier: &[&Review]) -> bool {
    earlier.iter().any(|review| {
        let same = (review.part.as_ref()).is_some_and(|part| part.patch_id == commit.patch_id);
        same && review.state == ReviewState::Finished && !review.steered()
    })
}

#[cfg(test)]
mod tests;
