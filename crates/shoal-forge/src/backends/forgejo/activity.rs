use anyhow::{Context, Result, anyhow, ensure};
use serde_json::Value;

use super::{Forgejo, actions};
use crate::{
    activity::status::{Verdict, forgejo_reviews},
    backends::{
        forgejo::threads::{inline_comments, review_comments, thread_key, threads},
        rest::{RestReads, ReviewActivity, fingerprints, review_fingerprints},
    },
    items::discussion::{Views, login},
    transport::{
        account::Account,
        api::{Request, TransportRequests},
        backend::LoginHint,
    },
    updates::{Entry, HeadCheck, ReviewPart, check_description},
};
use shoal_forge_types::{
    ForgeRepo,
    activity::view::{Details, Review},
    ci::check_state::CheckState,
    items::link::ItemKind,
    numbers::PullNumber,
};

mod view;

impl Views for Forgejo {
    async fn view_details(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        kind: ItemKind,
        number: u64,
        _comments: bool,
    ) -> Result<Details> {
        view::details(repo, account, kind, number)
            .await
            .hint_login(self)
    }

    async fn view_discussion(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        kind: ItemKind,
        number: u64,
        details: &mut Details,
        errors: &mut Vec<String>,
    ) -> Result<Option<Vec<Review>>> {
        view::discussion(repo, account, kind, number, details, errors)
            .await
            .hint_login(self)
    }
}

impl RestReads for Forgejo {
    async fn discussion(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        _kind: ItemKind,
        number: u64,
    ) -> Result<Vec<(String, Entry)>> {
        let endpoint = repo.repo_endpoint(&format!("issues/{number}/comments"));
        let comments = repo.pages(account, &endpoint).await?;
        fingerprints(&comments, &["body", "updated_at"], |comment| {
            login(&comment["user"])
        })
    }

    async fn review_activity(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> ReviewActivity {
        match review_comments(repo, account, number).await {
            Ok(read) => review_activity(read),
            Err(error) => ReviewActivity {
                lines: Err(anyhow!("the reviews holding them are unread: {error:#}")),
                reviews: Err(error),
            },
        }
    }

    async fn checks(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        _number: PullNumber,
        head: Option<&shoal_refs::CommitId>,
    ) -> Result<Vec<HeadCheck>> {
        let head = head
            .map(shoal_refs::CommitId::as_str)
            .context("PR has no head commit")?;
        let endpoint = repo.repo_endpoint(&format!("commits/{head}/status?limit=50"));
        let combined = repo.send(account, &Request::get(endpoint)).await?;
        statuses(&combined)
    }

    async fn verdicts(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Vec<(String, Verdict)>> {
        let endpoint = repo.repo_endpoint(&format!("pulls/{number}/reviews"));
        forgejo_reviews(&repo.pages(account, &endpoint).await?)
    }
}

/// Requesting a reviewer adds a `REQUEST_REVIEW` record, and a draft is
/// `PENDING`.
fn submitted(review: &Value) -> bool {
    !matches!(review["state"].as_str(), Some("PENDING" | "REQUEST_REVIEW"))
}

/// The submitted reviews of `read`, and the line comments in them. A reply
/// joins the review of its thread, which moves its `comments_count` and
/// `updated_at`, so the review's entry leaves them out.
fn review_activity(mut read: Vec<(Value, Result<Value>)>) -> ReviewActivity {
    read.retain(|(review, _)| submitted(review));
    let reviews: Vec<Value> = read.iter().map(|(review, _)| review.clone()).collect();
    // Sorted, so the fingerprint reads the same whether serde_json keeps
    // keys sorted or in insertion order; links migration 7 writes it too.
    let reviews = review_fingerprints(
        &reviews,
        &["body", "dismissed", "stale", "state"],
        |review| login(&review["user"]),
        |_| Some(ReviewPart::Review),
    );
    let comments = (read.into_iter())
        .map(|(review, comments)| Ok((review, comments?)))
        .collect::<Result<Vec<_>>>();
    ReviewActivity {
        reviews,
        lines: comments.and_then(|comments| line_entries(&comments)),
    }
}

/// The line comments of `reviews`, each in the thread it is in, as Forgejo's
/// web UI groups them.
fn line_entries(reviews: &[(Value, Value)]) -> Result<Vec<(String, Entry)>> {
    let comments = inline_comments(reviews);
    let threads = threads(&comments);
    let values: Vec<Value> = comments
        .iter()
        .map(|(_, comment)| (*comment).clone())
        .collect();
    let entries = fingerprints(&values, &["body"], |comment| login(&comment["user"]))?;
    let parts = comments.iter().map(|(review, comment)| {
        let thread = threads.get(&thread_key(*review, comment))?;
        Some(ReviewPart::line(comment["id"].as_u64()?, thread.first))
    });
    Ok((entries.into_iter().zip(parts))
        .map(|((key, entry), part)| (key, entry.of_review(part)))
        .collect())
}

/// A commit without statuses has `"statuses": null`.
fn statuses(combined: &Value) -> Result<Vec<HeadCheck>> {
    let statuses = match &combined["statuses"] {
        Value::Null => &[][..],
        statuses => statuses.as_array().context("invalid Forgejo CI statuses")?,
    };
    ensure!(
        combined["total_count"].as_u64() == Some(statuses.len() as u64),
        "Forgejo returned a partial page of CI statuses"
    );
    statuses
        .iter()
        .map(|status| {
            let name = status["context"]
                .as_str()
                .context("Forgejo CI status has no context")?;
            let state = match status["status"].as_str() {
                Some("pending") if actions::status_waits(status) => CheckState::Waiting,
                Some("pending") => CheckState::Pending,
                Some("success") => CheckState::Success,
                Some("failure") if actions::status_cancelled(status) => CheckState::Cancelled,
                Some("failure") => CheckState::Failure,
                Some("warning") => CheckState::Warning,
                Some("skipped") => CheckState::Skipped,
                Some("error") => CheckState::Error,
                _ => anyhow::bail!("unknown Forgejo CI state"),
            };
            Ok(HeadCheck {
                name: name.into(),
                state,
                description: check_description(&status["description"]),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
