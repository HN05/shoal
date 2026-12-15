use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_refs::CommitId;
use shoal_store::{Key, State};
use shoal_store::kinds::{Index, Lifecycle, OnRemove, Reference};

use super::{OpenerKind, target::Stored as StoredTarget};
use crate::agent::Agent;
use crate::reviews::{CommitPart, Posted, ReviewId, ReviewState, Verdict};

shoal_store::stored_record! {
    /// A review of a workspace's work, which goes with that space: who
    /// writes it, what it is of, where it stands and what it found.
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

/// The pending review each writer other than a reviewer writes of a
/// workspace, of which there is one at most.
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

/// The reviews of each workspace.
pub(super) const BY_WORKSPACE: Index<StoredReview> = Index {
    name: "by_workspace",
    key: |review| Some(Key::new(review.workspace_id.as_str())),
};

/// The reviews each writer writes.
pub(super) const BY_OPENER: Index<StoredReview> = Index {
    name: "by_opener",
    key: |review| Some(opener_key(review.opener, &review.opener_id)),
};

/// The number of the workspace `workspace`'s next review, after its
/// highest.
pub(super) fn next_number(state: &State, workspace: &SpaceId) -> u32 {
    let reviews = state.find::<ReviewKind>(&BY_WORKSPACE, &Key::new(workspace.as_str()));
    reviews.map(|review| review.number).max().unwrap_or(0) + 1
}

pub(super) fn review_key(id: ReviewId) -> Key {
    Key::new(id.to_string())
}

pub(super) fn opener_key(opener: OpenerKind, id: &SpaceId) -> Key {
    Key::of(&[opener.as_str(), id.as_str()])
}

/// What a review's record keeps.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredReview {
    pub id: ReviewId,
    pub workspace_id: SpaceId,
    /// Its number among the workspace's reviews, from 1.
    pub number: u32,
    pub target: StoredTarget,
    /// Who writes it, and the space that does, space 0 for the user.
    pub opener: OpenerKind,
    pub opener_id: SpaceId,
    /// The reviewer's agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    pub state: ReviewState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// What posting it to its PR did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posted: Option<StoredPosted>,
    pub created_at: UnixTime,
    /// The commit it covers, and the one that commit is compared with: a
    /// reviewer's from its request, a written one's from its submit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<CommitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<CommitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The space whose process cancelled it, whose agents are not told
    /// about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled_by: Option<SpaceId>,
    /// Whether the reviewer it was asked of has yet to be told: from a
    /// wake's record until its message, so a request after a crash in
    /// between tells it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub untold: bool,
    /// How many of the influences that touched it, the earliest first,
    /// the user vouched for.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub vouched: usize,
    /// The commit of a series it reviews on its own; none for a review of
    /// a whole change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<StoredPart>,
}

/// What a review's record keeps of a [`CommitPart`].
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
    /// The record of the new pending review `id`, numbered `number`, of
    /// `target` of the workspace `workspace_id`, which `opener` writes,
    /// created at `now`.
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
            posted: None,
            created_at: now,
            head: None,
            base: None,
            ended_at: None,
            summary: None,
            cancelled_by: None,
            untold: false,
            vouched: 0,
            part: None,
        }
    }
}

/// What a review's record keeps of a [`Posted`].
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "posted", rename_all = "snake_case", deny_unknown_fields)]
pub enum StoredPosted {
    Posted { url: String },
    Failed { error: String },
}

/// What a review's record keeps of `posted`.
pub(super) fn stored_posted(posted: &Posted) -> StoredPosted {
    match posted.clone() {
        Posted::Posted { url } => StoredPosted::Posted { url },
        Posted::Failed { error } => StoredPosted::Failed { error },
    }
}

/// What posting a review did, as its record keeps it.
pub(super) fn read_posted(stored: &StoredPosted) -> Posted {
    match stored.clone() {
        StoredPosted::Posted { url } => Posted::Posted { url },
        StoredPosted::Failed { error } => Posted::Failed { error },
    }
}

#[cfg(test)]
mod tests;
