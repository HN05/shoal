//! What a review's row keeps as JSON beside its target: what posting the
//! review to its PR did, and the rest of the review that no column holds.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_refs::CommitId;
use shoal_store::records::Json;

use crate::reviews::{CommitPart, Posted, ReviewId};

shoal_store::stored_record! {
    /// A review's commits, times, summary and canceller, beside its
    /// workspace, opener, lifecycle and verdict.
    pub(crate) ReviewRecord(StoredReview) in reviews.record;
    schema = crate::SCHEMA;
    samples = tests::reviews();
}

shoal_store::stored_record! {
    /// What posting a review to its PR did, as the review's row keeps it.
    pub PostedRecord(StoredPosted) in reviews.posted;
    schema = crate::SCHEMA;
    samples = tests::posted();
}

/// What a review's record keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredReview {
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
#[derive(Serialize, Deserialize, JsonSchema)]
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
    /// The record of a review created at `now`.
    pub(crate) fn new(now: UnixTime) -> Self {
        Self {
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

/// What a review's row keeps of a [`Posted`].
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "posted", rename_all = "snake_case", deny_unknown_fields)]
pub enum StoredPosted {
    Posted { url: String },
    Failed { error: String },
}

/// The column of what posting a review did.
pub(super) fn posted_column(posted: &Posted) -> Json<PostedRecord> {
    Json::new(match posted.clone() {
        Posted::Posted { url } => StoredPosted::Posted { url },
        Posted::Failed { error } => StoredPosted::Failed { error },
    })
}

/// What posting a review did, as its column keeps it.
pub(super) fn read_posted(stored: Json<PostedRecord>) -> Posted {
    match stored.into_inner() {
        StoredPosted::Posted { url } => Posted::Posted { url },
        StoredPosted::Failed { error } => Posted::Failed { error },
    }
}

#[cfg(test)]
mod tests;
