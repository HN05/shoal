use anyhow::{Context, Result};
use shoal_store::watches::{Interest, Route, Watch};
use shoal_store::{Key, State, Store};

use super::{ReviewId, ReviewKind, StoredReview, of_workspace, records::review_key, stored};

struct SeriesLead;

impl Route for SeriesLead {
    type Source = ReviewKind;
    type Target = ReviewKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        [before, after]
            .into_iter()
            .filter_map(|state| lead(state.get::<ReviewKind>(key)?))
            .map(review_key)
            .collect()
    }
}

fn lead(review: &StoredReview) -> Option<ReviewId> {
    review.part.as_ref().map(|part| part.lead)
}

fn watch(store: &Store, id: ReviewId, series: Option<ReviewId>) -> Watch {
    let review = Interest::one::<ReviewKind>(review_key(id));
    let members = series.map(|id| Interest::one::<SeriesLead>(review_key(id)));
    store.watch_records(std::iter::once(review).chain(members))
}

pub(crate) async fn wait(store: &Store, id: ReviewId) -> Result<Watch> {
    let mut series = None;
    let mut changes = watch(store, id, series);
    loop {
        let state = store.state();
        let review = stored(&state, id).with_context(|| format!("review {id} does not exist"))?;
        if lead(review) != series {
            series = lead(review);
            changes = watch(store, id, series);
            continue;
        }
        if !pending(&state, review) {
            return Ok(changes);
        }
        drop(state);
        changes.changed().await;
    }
}

fn pending(state: &State, review: &StoredReview) -> bool {
    review.state.is_active()
        || lead(review).is_some_and(|series| {
            of_workspace(state, &review.workspace_id)
                .any(|member| lead(member) == Some(series) && member.state.is_active())
        })
}

#[cfg(test)]
mod tests;
