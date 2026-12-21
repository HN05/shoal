use anyhow::{Context as _, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::callers::{Caller, Requester as _};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reach::Question;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::time::UnixTime;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::reviews::{InfluenceKind, Review, ReviewId};
use crate::{Reviews, daemon::Daemon, store};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::repository::Selector;

shoal_store::stored_record! {
    pub(crate) InfluencesKind(StoredInfluences) kind reviewer_influences {
        const REFERENCES: &'static [Reference<StoredInfluences>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("reviewer",
            |influences| Some(Key::new(influences.reviewer.as_str())),
            OnRemove::Cascade,
        )];

        fn key(influences: &StoredInfluences) -> Key {
            Key::new(influences.reviewer.as_str())
        }

        fn space(influences: &StoredInfluences) -> Option<SpaceId> {
            Some(influences.reviewer.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = InfluencesWriter;
    samples = tests::influences();
}

impl Reviews {
    /// Call this before the request acts, so a crash never leaves its effect
    /// unrecorded. A space this machine does not run is left to the machine
    /// that does, where the request goes.
    pub async fn record_influence(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        kind: InfluenceKind,
    ) -> Result<()> {
        if !caller.influences_reviewers() {
            return Ok(());
        }
        let Ok(space) = daemon.spaces().selected_space(selector).await else {
            return Ok(());
        };
        self.record_influence_on(caller, &space.id, kind).await
    }

    pub async fn record_influence_on(
        &self,
        caller: &Caller,
        id: &SpaceId,
        kind: InfluenceKind,
    ) -> Result<()> {
        if !caller.influences_reviewers() || caller.space_id == *id {
            return Ok(());
        }
        if !store::is_reviewer(&self.store.state(), id) {
            return Ok(());
        }
        let (reviewer, by, at) = (id.clone(), caller.space_id.clone(), UnixTime::now());
        let records = self.records.clone();
        self.store
            .write(move |tx| {
                let pending = store::all_reviewing(&tx.state(), &reviewer);
                let finished = store::finished_by(&tx.read(), &*records, &reviewer)?;
                let influence = StoredInfluence {
                    kind,
                    by,
                    at,
                    reviews: touched(pending, &finished),
                    copy_of: None,
                };
                record(tx, &reviewer, influence);
                Ok(())
            })
            .await
    }

    /// Call this before the message goes out, since the message names none
    /// of the reviewers.
    pub async fn record_broadcast_influence(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        repository: Option<&Selector>,
    ) -> Result<()> {
        if !caller.influences_reviewers() {
            return Ok(());
        }
        let repository = match repository {
            Some(selector) => Some(
                daemon
                    .repositories()
                    .select_repository(selector.clone())
                    .await?
                    .id,
            ),
            None => None,
        };
        let reviewers = store::reviewer_spaces(&self.store.state());
        for reviewer in reviewers {
            if reached(daemon, caller, &reviewer, repository.as_ref()).await {
                (self.record_influence_on(caller, &reviewer, InfluenceKind::Message)).await?;
            }
        }
        Ok(())
    }
}

async fn reached(
    daemon: &dyn Daemon,
    caller: &Caller,
    reviewer: &SpaceId,
    repository: Option<&RepositoryId>,
) -> bool {
    let controls = daemon.scope().reaches(caller, reviewer, Question::Control);
    let controls = controls.await.unwrap_or(false);
    let workspace = daemon.spaces().workspace_by_id(reviewer).await.ok();
    let of = workspace
        .as_ref()
        .map(|workspace| workspace.repository_id());
    broadcast_reaches(controls, of, repository)
}

pub(crate) fn broadcast_reaches(
    controls: bool,
    of: Option<&RepositoryId>,
    repository: Option<&RepositoryId>,
) -> bool {
    let in_repository = match repository {
        Some(repository) => of == Some(repository),
        None => of.is_some(),
    };
    controls && in_repository
}

impl Reviews {
    pub async fn vouch(&self, daemon: &dyn Daemon, id: ReviewId, undo: bool) -> Result<Review> {
        self.store
            .write(move |tx| {
                let reviewer = store::reviewer(&tx.state(), id)
                    .context("the review has no reviewer that anyone could influence")?;
                let count = during(of_reviewer(&tx.state(), &reviewer), id).count();
                store::set_vouched(tx, id, if undo { 0 } else { count });
                Ok(())
            })
            .await?;
        self.review(daemon, id).await
    }
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredInfluences {
    reviewer: SpaceId,
    influences: Vec<StoredInfluence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredInfluence {
    pub kind: InfluenceKind,
    pub by: SpaceId,
    pub at: UnixTime,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<ReviewId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_of: Option<Origin>,
}

/// A reviewer's influences only grow, so an index names one for good.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Origin {
    reviewer: SpaceId,
    index: usize,
}

impl StoredInfluence {
    fn origin(&self, reviewer: &SpaceId, index: usize) -> Origin {
        self.copy_of.clone().unwrap_or_else(|| Origin {
            reviewer: reviewer.clone(),
            index,
        })
    }
}

/// The reviewer may yet agree to settle the open findings of `finished`.
pub(crate) fn touched(pending: Vec<ReviewId>, finished: &[Review]) -> Vec<ReviewId> {
    let open = (finished.iter())
        .filter(|review| review.unresolved().next().is_some())
        .map(|review| review.id);
    pending.into_iter().chain(open).collect()
}

/// Every influence so far comes into each review that counts the thread,
/// since the reviewer agrees with what it was told, even to a finding
/// reopened after the influence. Another space, such as one the finding was
/// forwarded to, is refused: nothing records what it was told.
pub fn record_reviewer_agreement(
    tx: &Write<'_>,
    id: ReviewId,
    thread: i64,
    by: &SpaceId,
) -> Result<()> {
    let Some(reviewer) = store::reviewer(&tx.state(), id) else {
        return Ok(());
    };
    ensure!(
        *by == reviewer,
        "only the review's reviewer, or the user, agrees to settle its finding"
    );
    let heard = of_reviewer(&tx.state(), &reviewer);
    if heard.is_empty() {
        return Ok(());
    }
    let reopened = store::reopens::reviews_of(&tx.state(), thread);
    for review in std::iter::once(id).chain(reopened) {
        bring_into(tx, (&reviewer, &heard), review)?;
    }
    Ok(())
}

/// An influence new to the review withdraws the user's vouch, for the user
/// to vouch again over all of them.
fn bring_into(
    tx: &Write<'_>,
    (agreeing, heard): (&SpaceId, &[StoredInfluence]),
    id: ReviewId,
) -> Result<()> {
    let Some(reviewer) = store::reviewer(&tx.state(), id) else {
        return Ok(());
    };
    let mut influences = of_reviewer(&tx.state(), &reviewer);
    let new = match reviewer == *agreeing {
        true => touch_all(&mut influences, id),
        false => copy_into((&reviewer, &mut influences), (agreeing, heard), id),
    };
    if !new {
        return Ok(());
    }
    let record = StoredInfluences {
        reviewer,
        influences,
    };
    tx.put(&InfluencesWriter::new(), record);
    store::set_vouched(tx, id, 0);
    Ok(())
}

/// Returns whether one did not touch the review yet.
pub(crate) fn touch_all(influences: &mut [StoredInfluence], id: ReviewId) -> bool {
    let mut touched = false;
    for influence in influences
        .iter_mut()
        .filter(|influence| !influence.reviews.contains(&id))
    {
        influence.reviews.push(id);
        touched = true;
    }
    touched
}

/// Returns whether one copy was new.
pub(crate) fn copy_into(
    (reviewer, influences): (&SpaceId, &mut Vec<StoredInfluence>),
    (agreeing, heard): (&SpaceId, &[StoredInfluence]),
    id: ReviewId,
) -> bool {
    let copied: Vec<Origin> = (influences.iter().enumerate())
        .filter(|(_, held)| held.reviews.contains(&id))
        .map(|(index, held)| held.origin(reviewer, index))
        .collect();
    let new: Vec<StoredInfluence> = (heard.iter().enumerate())
        .map(|(index, influence)| (influence.origin(agreeing, index), influence))
        .filter(|(origin, _)| !copied.contains(origin))
        .map(|(origin, influence)| StoredInfluence {
            reviews: vec![id],
            copy_of: Some(origin),
            ..influence.clone()
        })
        .collect();
    influences.extend_from_slice(&new);
    !new.is_empty()
}

pub(crate) fn record(tx: &Write<'_>, reviewer: &SpaceId, influence: StoredInfluence) {
    let mut influences = of_reviewer(&tx.state(), reviewer);
    influences.push(influence);
    let record = StoredInfluences {
        reviewer: reviewer.clone(),
        influences,
    };
    tx.put(&InfluencesWriter::new(), record);
}

pub(crate) fn of_reviewer(state: &State, reviewer: &SpaceId) -> Vec<StoredInfluence> {
    (state.get::<InfluencesKind>(&Key::new(reviewer.as_str())))
        .map(|record| record.influences.clone())
        .unwrap_or_default()
}

/// A request never wakes an influenced reviewer again.
pub(crate) fn influenced(state: &State, reviewer: &SpaceId) -> bool {
    state
        .get::<InfluencesKind>(&Key::new(reviewer.as_str()))
        .is_some()
}

pub(crate) fn during(
    influences: Vec<StoredInfluence>,
    review: ReviewId,
) -> impl Iterator<Item = StoredInfluence> {
    (influences.into_iter()).filter(move |influence| influence.reviews.contains(&review))
}

#[cfg(test)]
mod tests;
