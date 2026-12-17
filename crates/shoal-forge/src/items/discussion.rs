use anyhow::{Context, Result};
use serde_json::Value;
use shoal_refs::CommitId;

use crate::transport::account::Account;
use shoal_forge_types::{
    ForgeRepo,
    activity::view::{Details, Review, ReviewComment, SubmittedReviewState},
    backends::ForgeKind,
    items::link::ItemKind,
    numbers::CommentId,
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Views {
    async fn view_details(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        kind: ItemKind,
        number: u64,
        comments: bool,
    ) -> Result<Details>;

    async fn view_discussion(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        kind: ItemKind,
        number: u64,
        details: &mut Details,
        errors: &mut Vec<String>,
    ) -> Result<Option<Vec<Review>>>;
}

pub(crate) fn review_state(state: Option<&str>) -> Result<Option<SubmittedReviewState>> {
    Ok(Some(match state.context("review has no state")? {
        "APPROVED" => SubmittedReviewState::Approved,
        "CHANGES_REQUESTED" | "REQUEST_CHANGES" => SubmittedReviewState::ChangesRequested,
        "COMMENTED" | "COMMENT" => SubmittedReviewState::Commented,
        "DISMISSED" => SubmittedReviewState::Dismissed,
        "PENDING" | "REQUEST_REVIEW" => return Ok(None),
        other => anyhow::bail!("unknown review state {other}"),
    }))
}

pub(crate) fn review_comment(
    comment: &Value,
    line: &Value,
    original: &Value,
    thread: CommentId,
    (resolved, resolver): (Option<bool>, Option<String>),
) -> ReviewComment {
    let positive = |value: &Value| value.as_u64().filter(|line| *line > 0);
    ReviewComment {
        id: CommentId::new(comment["id"].as_u64().unwrap_or_default()),
        post: None,
        thread,
        author: login(&comment["user"]),
        created_at: text_field(&comment["created_at"]),
        path: text_field(&comment["path"]),
        line: positive(line).or_else(|| positive(original)),
        body: text_field(&comment["body"]),
        resolved,
        resolver,
        reactions: Vec::new(),
    }
}

pub(crate) fn required(value: &Value, field: &str) -> Result<String> {
    value
        .as_str()
        .map(str::to_owned)
        .with_context(|| format!("item has no {field}"))
}

pub(crate) fn text_field(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

pub(crate) fn commit_field(value: &Value) -> Option<CommitId> {
    value
        .as_str()
        .filter(|sha| !sha.is_empty())
        .map(CommitId::from)
}

/// A deleted account has no user.
pub(crate) fn login(user: &Value) -> String {
    user["login"].as_str().unwrap_or("ghost").to_owned()
}

pub(crate) fn labels(labels: &Value) -> Vec<String> {
    labels
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|label| label["name"].as_str().map(str::to_owned))
        .collect()
}
