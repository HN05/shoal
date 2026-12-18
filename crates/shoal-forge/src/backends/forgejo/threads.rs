use std::collections::BTreeMap;

use anyhow::{Context, Result};
use futures_util::StreamExt;
use serde_json::Value;

use crate::items::discussion::login;

use crate::transport::{
    account::Account,
    api::{Request, TransportRequests},
};
use shoal_forge_types::{
    ForgeRepo,
    items::review::thread::{Target, Thread},
    numbers::{CommentId, PullNumber},
};

/// A burst of connections can be refused.
const REVIEW_READS: usize = 4;

pub(crate) async fn review_comments(
    repo: &ForgeRepo,
    account: &Account,
    number: PullNumber,
) -> Result<Vec<(Value, Result<Value>)>> {
    let endpoint = repo.repo_endpoint(&format!("pulls/{number}/reviews"));
    let reviews = repo.pages(account, &endpoint).await?;
    Ok(futures_util::stream::iter(reviews)
        .map(|review| async move {
            let comments = inline_comments_of(repo, account, number, &review).await;
            (review, comments)
        })
        .buffered(REVIEW_READS)
        .collect()
        .await)
}

pub(crate) async fn all_review_comments(
    repo: &ForgeRepo,
    account: &Account,
    number: PullNumber,
) -> Result<Vec<(Value, Value)>> {
    review_comments(repo, account, number)
        .await?
        .into_iter()
        .map(|(review, comments)| Ok((review, comments?)))
        .collect()
}

async fn inline_comments_of(
    repo: &ForgeRepo,
    account: &Account,
    number: PullNumber,
    review: &Value,
) -> Result<Value> {
    let id = review["id"].as_u64().context("Forgejo review has no ID")?;
    if review["comments_count"].as_u64().unwrap_or_default() == 0 {
        return Ok(Value::Array(Vec::new()));
    }
    let endpoint = repo.repo_endpoint(&format!("pulls/{number}/reviews/{id}/comments"));
    repo.send(account, &Request::get(endpoint)).await
}

pub(crate) fn thread(reviews: &[(Value, Value)], comment: CommentId) -> Option<Thread> {
    let comments = inline_comments(reviews);
    let found = comments.iter().find(|(_, value)| value["id"] == comment)?;
    let key = thread_key(found.0, found.1);
    let thread: Vec<&Value> = comments
        .iter()
        .filter(|(review, value)| thread_key(*review, value) == key)
        .map(|(_, value)| *value)
        .collect();
    let first = thread.iter().min_by_key(|value| value["id"].as_u64())?;
    Some(Thread {
        first: CommentId::new(first["id"].as_u64()?),
        replies: thread.len() - 1,
        resolved: Some(thread.iter().any(|value| !value["resolver"].is_null())),
        target: Target::Forgejo {
            review: key.review,
            path: key.path,
            line: first_line(first),
            extra_lines: first["extra_lines_count"].as_i64().unwrap_or_default(),
        },
    })
}

pub(crate) fn inline_comments(reviews: &[(Value, Value)]) -> Vec<(u64, &Value)> {
    reviews
        .iter()
        .flat_map(|(review, comments)| {
            let review = review["id"].as_u64().unwrap_or_default();
            comments
                .as_array()
                .into_iter()
                .flatten()
                .map(move |comment| (review, comment))
        })
        .collect()
}

/// Forgejo's API reports only reviews' inline comments, so Shoal groups them
/// into threads as its web UI does: Forgejo adds a comment to the thread of
/// its review that ends on the same line, and starts one otherwise.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ThreadKey {
    review: u64,
    path: String,
    /// The last line of the comment's range, negative on the old side.
    line: i64,
}

pub(crate) fn thread_key(review: u64, comment: &Value) -> ThreadKey {
    let line = first_line(comment);
    let extra = comment["extra_lines_count"].as_i64().unwrap_or_default();
    ThreadKey {
        review,
        path: comment["path"].as_str().unwrap_or_default().to_owned(),
        line: if line < 0 { line - extra } else { line + extra },
    }
}

/// Negative on the old side.
fn first_line(comment: &Value) -> i64 {
    let side = |field: &str| comment[field].as_i64().filter(|line| *line > 0);
    side("position")
        .or_else(|| side("original_position").map(|line| -line))
        .unwrap_or_default()
}

/// Each thread's first comment and who resolved it. Forgejo marks
/// resolution on one comment of the thread, which the web UI shows for all.
pub(crate) fn threads(comments: &[(u64, &Value)]) -> BTreeMap<ThreadKey, ForgejoThread> {
    let mut threads: BTreeMap<_, ForgejoThread> = BTreeMap::new();
    for (review, comment) in comments {
        let Some(id) = comment["id"].as_u64() else {
            continue;
        };
        let resolver = &comment["resolver"];
        let resolved = (!resolver.is_null()).then(|| login(resolver));
        let thread = threads
            .entry(thread_key(*review, comment))
            .or_insert(ForgejoThread {
                first: id,
                resolver: None,
            });
        thread.first = thread.first.min(id);
        thread.resolver = thread.resolver.take().or(resolved);
    }
    threads
}

/// A thread's first comment and who resolved it, none while it is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ForgejoThread {
    pub first: u64,
    pub resolver: Option<String>,
}

#[cfg(test)]
mod tests;
