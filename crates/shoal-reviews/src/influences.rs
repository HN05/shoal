use anyhow::{Context as _, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::callers::{Caller, Requester as _};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::time::UnixTime;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::reviews::{InfluenceKind, Review, ReviewId};
use crate::{Reviews, daemon::Daemon, store};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::repository::Selector;

shoal_store::stored_record! {
    /// What parties other than the user did to a reviewer, which goes with
    /// the reviewer's space.
    pub(crate) InfluencesKind(StoredInfluences) kind reviewer_influences {
        const REFERENCES: &'static [Reference<StoredInfluences>] = &[Reference::table(
            "reviewer",
            ("spaces", "id"),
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
    /// Record that `caller` influenced the agent of the space `selector`
    /// names as `kind`, when that space is a reviewer's: before the request
    /// acts, so a crash never leaves its effect unrecorded. The user's
    /// requests, and a reviewer's on its own space, influence nothing. A
    /// space this machine does not run is left to the machine that does,
    /// where the request goes.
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

    /// Record that `caller` influenced the agent of the space `id` as
    /// `kind`, as [`Self::record_influence`] does.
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

    /// Record that `caller`'s message to every agent it reaches, of
    /// `repository` when it names one, influences each reviewer it reaches,
    /// before the message goes out, since the message names none of them.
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

/// Whether a message from `caller` to every agent of `repository`, or of
/// every repository without one, reaches the reviewer in the space
/// `reviewer`, as [`broadcast_reaches`] decides. One gone meanwhile gets no
/// message.
async fn reached(
    daemon: &dyn Daemon,
    caller: &Caller,
    reviewer: &SpaceId,
    repository: Option<&RepositoryId>,
) -> bool {
    let controls = (daemon.scope().controls(caller, reviewer).await).unwrap_or(false);
    let workspace = daemon.spaces().workspace_by_id(reviewer).await.ok();
    let of = workspace
        .as_ref()
        .map(|workspace| workspace.repository_id());
    broadcast_reaches(controls, of, repository)
}

/// Whether a message to every agent the sender `controls`, of
/// `repository` when it names one, reaches a reviewer of the repository
/// `of`, none once the reviewer is gone.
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
    /// Vouch for review `id` over the influences on its reviewer so far,
    /// or withdraw the vouch when `undo`: the review attests again until
    /// another influence. A review the user or a space wrote has no
    /// reviewer to influence.
    pub async fn vouch(&self, daemon: &dyn Daemon, id: ReviewId, undo: bool) -> Result<Review> {
        self.store
            .write(move |tx| {
                let reviewer = store::reviewer(&tx.state(), id).with_context(|| {
                    format!("review {id} has no reviewer that anyone could influence")
                })?;
                let count = during(of_reviewer(&tx.state(), &reviewer), id).count();
                store::set_vouched(tx, id, if undo { 0 } else { count });
                Ok(())
            })
            .await?;
        self.review(daemon, id).await
    }
}

/// The influences on one reviewer, oldest first.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredInfluences {
    reviewer: SpaceId,
    influences: Vec<StoredInfluence>,
}

/// One influence: how, by which space, when, the reviews it touched, as
/// [`touched`] picks them, and for a copy, the influence it copies.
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

/// Where an influence was recorded first: the reviewer it was on, and its
/// place among that reviewer's influences, which only grow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Origin {
    reviewer: SpaceId,
    index: usize,
}

impl StoredInfluence {
    /// Where it was recorded first, as the influence at `index` among those
    /// on `reviewer`.
    fn origin(&self, reviewer: &SpaceId, index: usize) -> Origin {
        self.copy_of.clone().unwrap_or_else(|| Origin {
            reviewer: reviewer.clone(),
            index,
        })
    }
}

/// The reviews an influence on a reviewer touches: those it writes,
/// `pending`, one or each of a series' it has yet to submit, and each of
/// its `finished` reviews with findings still open, whose settling the
/// reviewer may yet agree to.
pub(crate) fn touched(pending: Vec<ReviewId>, finished: &[Review]) -> Vec<ReviewId> {
    let open = (finished.iter())
        .filter(|review| review.unresolved().next().is_some())
        .map(|review| review.id);
    pending.into_iter().chain(open).collect()
}

/// Record that the space `by`, the reviewer of review `id`, agreed to
/// settle its finding in the thread `thread`: every influence on the
/// reviewer so far comes into each review that counts the thread, its own
/// and those that reopened it, since the reviewer agrees with what it was
/// told, even to a finding reopened after the influence. Another space,
/// such as one the finding was forwarded to, is refused: nothing records
/// what it was told.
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
        "only the reviewer of review {id}, or the user, agrees to settle its finding"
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

/// Bring the influences `heard` on the reviewer in the space `agreeing`
/// into review `id`, as [`touch_all`] does for its own reviewer and
/// [`copy_into`] for another. One new to the review withdraws the user's
/// vouch, for the user to vouch again over all of them.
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

/// Make each of `influences` touch review `id`: whether one did not yet.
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

/// Add to `influences`, those on the reviewer in the space `reviewer`, a
/// copy that touches review `id` of each of `heard`, those on the reviewer
/// in the space `agreeing`, that none of them copies yet: whether one was
/// new.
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

/// Record `influence` on the reviewer in the space `reviewer`.
pub(crate) fn record(tx: &Write<'_>, reviewer: &SpaceId, influence: StoredInfluence) {
    let mut influences = of_reviewer(&tx.state(), reviewer);
    influences.push(influence);
    let record = StoredInfluences {
        reviewer: reviewer.clone(),
        influences,
    };
    tx.put(&InfluencesWriter::new(), record);
}

/// The influences on the reviewer in the space `reviewer`, oldest first.
pub(crate) fn of_reviewer(state: &State, reviewer: &SpaceId) -> Vec<StoredInfluence> {
    (state.get::<InfluencesKind>(&Key::new(reviewer.as_str())))
        .map(|record| record.influences.clone())
        .unwrap_or_default()
}

/// Whether anyone but the user influenced the reviewer in the space
/// `reviewer`, which a request then never wakes again.
pub(crate) fn influenced(state: &State, reviewer: &SpaceId) -> bool {
    state
        .get::<InfluencesKind>(&Key::new(reviewer.as_str()))
        .is_some()
}

/// Of `influences`, those that touched review `review`.
pub(crate) fn during(
    influences: Vec<StoredInfluence>,
    review: ReviewId,
) -> impl Iterator<Item = StoredInfluence> {
    (influences.into_iter()).filter(move |influence| influence.reviews.contains(&review))
}

#[cfg(test)]
mod tests;
