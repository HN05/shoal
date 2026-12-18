use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use super::{Forgejo, threads};
use crate::{
    capability,
    items::{
        pull_diff::PullDiffs,
        review::{PlacedReview, Reviews, Submission, diff::Diff},
    },
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
    updates::{activity_key, id_text},
};
use shoal_forge_types::{
    ForgeRepo,
    capability::Capability,
    items::{
        item::Current,
        review::{
            ReviewVerdict, Side,
            reviewers::Reviewer,
            thread::{Target, Thread},
        },
    },
    numbers::{CommentId, PullNumber},
    raw::HttpMethod,
};

mod reviewers;

impl Reviews for Forgejo {
    async fn reviewers(&self, repo: &ForgeRepo, account: &Account) -> Result<Vec<Reviewer>> {
        let (users, teams) = tokio::try_join!(
            reviewers::users(repo, account),
            reviewers::teams(repo, account),
        )?;
        Ok(users.into_iter().chain(teams).collect())
    }

    async fn thread(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
        comment: CommentId,
    ) -> Result<Option<Thread>> {
        let reviews = threads::all_review_comments(repo, account, number).await?;
        Ok(threads::thread(&reviews, comment))
    }

    fn reply(
        &self,
        repo: &ForgeRepo,
        number: PullNumber,
        thread: &Thread,
        body: &str,
    ) -> Result<Request> {
        let Target::Forgejo {
            review,
            path,
            line,
            extra_lines,
        } = &thread.target
        else {
            bail!("not a Forgejo review thread");
        };
        let side = if *line < 0 {
            "old_position"
        } else {
            "new_position"
        };
        Ok(Request::new(
            HttpMethod::Post,
            repo.repo_endpoint(&format!("pulls/{number}/reviews/{review}/comments")),
            Some(json!({ "body": body, "path": path, side: line.abs(),
                "extra_lines_count": extra_lines })),
        ))
    }

    fn resolution(
        &self,
        _repo: &ForgeRepo,
        _number: PullNumber,
        _thread: &Thread,
        _resolved: bool,
    ) -> Result<Request> {
        Err(capability::unsupported(self, Capability::ResolveThreads))
    }

    async fn pr_diff(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        current: &Current,
    ) -> Result<Diff> {
        diff(repo, account, current).await
    }

    fn review(
        &self,
        repo: &ForgeRepo,
        number: PullNumber,
        review: &PlacedReview,
    ) -> Result<Submission> {
        Ok(submit(repo, number, review))
    }

    async fn review_keys(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
        review: &PlacedReview<'_>,
        responses: &[Value],
    ) -> Result<Vec<String>> {
        let response = responses.first().context("the review was not posted")?;
        let id = response.get("id").context("the review has no ID")?;
        // Without its comments the review's own key still keeps the review
        // from being reported back.
        let comments = match review.comments.is_empty() {
            true => Value::Null,
            false => {
                let id = id_text(id);
                let endpoint = repo.repo_endpoint(&format!("pulls/{number}/reviews/{id}/comments"));
                let read = repo.send(account, &Request::get(endpoint)).await;
                read.unwrap_or_default()
            }
        };
        keys(response, &comments)
    }
}

async fn diff(repo: &ForgeRepo, account: &Account, current: &Current) -> Result<Diff> {
    let number = PullNumber::new(current.item.number);
    let diff = Forgejo.pull_diff(repo, account, number).await?;
    Diff::parse(&String::from_utf8_lossy(&diff))
}

/// A comment's position is its line on its side, and zero on the other.
fn submit(repo: &ForgeRepo, number: PullNumber, review: &PlacedReview) -> Submission {
    let event = match review.verdict {
        ReviewVerdict::Comment => "COMMENT",
        ReviewVerdict::Approve => "APPROVED",
        ReviewVerdict::RequestChanges => "REQUEST_CHANGES",
    };
    let comments: Vec<_> = review
        .comments
        .iter()
        .map(|placed| {
            let line = placed.comment.line;
            let (new, old) = match placed.comment.side {
                Side::New => (line, 0),
                Side::Old => (0, line),
            };
            json!({
                "path": placed.file.path,
                "new_position": new,
                "old_position": old,
                "body": placed.comment.body,
            })
        })
        .collect();
    let mut body = json!({ "event": event, "body": review.body, "comments": comments });
    if let Some(head) = review.head {
        body["commit_id"] = head.into();
    }
    let endpoint = repo.repo_endpoint(&format!("pulls/{number}/reviews"));
    Submission::posting(vec![Request::new(HttpMethod::Post, endpoint, Some(body))])
}

/// The keys of the review `response` names, and of its line `comments`,
/// which the review's read records as entries of their own.
fn keys(response: &Value, comments: &Value) -> Result<Vec<String>> {
    let id = response.get("id").context("the review has no ID")?;
    let comments = (comments.as_array().into_iter().flatten())
        .filter_map(|comment| comment.get("id"))
        .map(|id| activity_key("inline", id));
    Ok(std::iter::once(activity_key("reviews", id))
        .chain(comments)
        .collect())
}

#[cfg(test)]
mod tests;
