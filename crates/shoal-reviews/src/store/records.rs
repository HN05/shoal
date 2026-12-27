use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_refs::CommitId;
use shoal_store::kinds::{Index, Lifecycle, OnRemove, Reference};
use shoal_store::{Key, State};

use super::{OpenerKind, opener::StoredForge, target::Stored as StoredTarget};
use crate::agent::Agent;
use crate::reviews::{CommitPart, Publication, ReviewId, ReviewState, Verdict};

shoal_store::stored_record! {
    pub(crate) ReviewKind(StoredReview) kind reviews {
        const REFERENCES: &'static [Reference<StoredReview>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |review| Some(Key::new(review.workspace_id.as_str())),
            OnRemove::Cascade,
        )];
        const UNIQUE: &'static [Index<StoredReview>] = &[PENDING_OF_WRITER];
        const INDEXES: &'static [Index<StoredReview>] = &[BY_WORKSPACE, BY_OPENER];
        const LIFECYCLE: Option<Lifecycle<StoredReview>> = Some(Lifecycle {
            field: "state",
            state: |review| review.state.as_str(),
            moves: &[
                (ReviewState::Pending.as_str(), ReviewState::Finished.as_str()),
                (ReviewState::Pending.as_str(), ReviewState::Cancelled.as_str()),
            ],
        });

        fn key(review: &StoredReview) -> Key {
            review_key(review.id)
        }

        fn space(review: &StoredReview) -> Option<SpaceId> {
            Some(review.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = ReviewWriter;
    samples = tests::reviews();
}

const PENDING_OF_WRITER: Index<StoredReview> = Index {
    name: "pending_of_writer",
    key: |review| {
        let written = review.opener != OpenerKind::Reviewer;
        (written && review.state == ReviewState::Pending).then(|| {
            let parts = [
                review.workspace_id.as_str(),
                review.opener.as_str(),
                review.opener_id.as_str(),
            ];
            Key::of(&parts)
        })
    },
};

pub(super) const BY_WORKSPACE: Index<StoredReview> = Index {
    name: "by_workspace",
    key: |review| Some(Key::new(review.workspace_id.as_str())),
};

pub(super) const BY_OPENER: Index<StoredReview> = Index {
    name: "by_opener",
    key: |review| Some(opener_key(review.opener, &review.opener_id)),
};

pub(super) fn next_number(state: &State, workspace: &SpaceId) -> u32 {
    let reviews = state.find::<ReviewKind>(&BY_WORKSPACE, &Key::new(workspace.as_str()));
    reviews.map(|review| review.number).max().unwrap_or(0) + 1
}

pub(crate) fn review_key(id: ReviewId) -> Key {
    Key::new(id.to_string())
}

pub(super) fn opener_key(opener: OpenerKind, id: &SpaceId) -> Key {
    Key::of(&[opener.as_str(), id.as_str()])
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredReview {
    pub id: ReviewId,
    pub workspace_id: SpaceId,
    pub number: u32,
    pub target: StoredTarget,
    pub opener: OpenerKind,
    pub opener_id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    pub state: ReviewState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published: Option<StoredPublication>,
    pub created_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<CommitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<CommitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled_by: Option<SpaceId>,
    /// Set from a wake's record until its message, so a request after a
    /// crash in between tells the reviewer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub untold: bool,
    /// How many of the influences that touched the review, the earliest
    /// first, the user vouched for.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub vouched: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<StoredPart>,
    /// Who wrote it on the forge, for a review Shoal imported from there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge: Option<StoredForge>,
    /// The turn of its reviewer that ended with nothing left to continue the
    /// review, once its requester was told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stalled_turn: Option<i64>,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredPart {
    pub series: CommitId,
    pub base: CommitId,
    pub lead: ReviewId,
    pub position: u32,
    pub count: u32,
    pub subject: String,
    pub patch_id: String,
}

impl From<StoredPart> for CommitPart {
    fn from(part: StoredPart) -> Self {
        Self {
            series: part.series,
            base: part.base,
            lead: part.lead,
            position: part.position,
            count: part.count,
            subject: part.subject,
            patch_id: part.patch_id,
        }
    }
}

impl From<CommitPart> for StoredPart {
    fn from(part: CommitPart) -> Self {
        Self {
            series: part.series,
            base: part.base,
            lead: part.lead,
            position: part.position,
            count: part.count,
            subject: part.subject,
            patch_id: part.patch_id,
        }
    }
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

impl StoredReview {
    pub(crate) fn new(
        (id, number): (ReviewId, u32),
        (workspace_id, target): (&SpaceId, StoredTarget),
        (opener, opener_id, agent): (OpenerKind, SpaceId, Option<Agent>),
        now: UnixTime,
    ) -> Self {
        Self {
            id,
            workspace_id: workspace_id.clone(),
            number,
            target,
            opener,
            opener_id,
            agent,
            state: ReviewState::Pending,
            verdict: None,
            published: None,
            created_at: now,
            head: None,
            base: None,
            ended_at: None,
            summary: None,
            cancelled_by: None,
            untold: false,
            vouched: 0,
            part: None,
            forge: None,
            stalled_turn: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "publication", rename_all = "snake_case", deny_unknown_fields)]
pub enum StoredPublication {
    Sending { url: String },
    Published { url: String },
    Failed { error: String },
}

pub(super) fn stored_publication(publication: &Publication) -> StoredPublication {
    match publication.clone() {
        Publication::Sending { url } => StoredPublication::Sending { url },
        Publication::Published { url } => StoredPublication::Published { url },
        Publication::Failed { error } => StoredPublication::Failed { error },
    }
}

pub(super) fn read_publication(stored: &StoredPublication) -> Publication {
    match stored.clone() {
        StoredPublication::Sending { url } => Publication::Sending { url },
        StoredPublication::Published { url } => Publication::Published { url },
        StoredPublication::Failed { error } => Publication::Failed { error },
    }
}

#[cfg(test)]
mod tests;
