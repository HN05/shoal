use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::{GitLab, latest_statuses, notes, status_state, username};
use crate::{
    activity::status::Verdict,
    backends::rest::{RestReads, review_fingerprints},
    items::{
        discussion::{Views, commit_field},
        item::{ItemSteps, text},
    },
    transport::{
        account::Account,
        api::{Request, TransportRequests},
        backend::LoginHint,
    },
    updates::{Entry, HeadCheck, ReviewPart, check_description},
};
use shoal_forge_types::{
    ForgeRepo,
    activity::view::{
        AutoMerge, Comment, Details, PrDetails, Review, ReviewComment, SubmittedReviewState,
    },
    ci::check_state::CheckState,
    items::{action::MergeMethod, item::ItemState, link::ItemKind},
    numbers::{CommentId, PullNumber},
};

impl Views for GitLab {
    async fn view_details(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        kind: ItemKind,
        number: u64,
        _comments: bool,
    ) -> Result<Details> {
        view_details(repo, account, kind, number)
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
        _errors: &mut Vec<String>,
    ) -> Result<Option<Vec<Review>>> {
        view_discussion(repo, account, kind, number, details)
            .await
            .hint_login(self)
    }
}

impl RestReads for GitLab {
    async fn discussion(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        kind: ItemKind,
        number: u64,
    ) -> Result<Vec<(String, Entry)>> {
        let endpoint = format!("{}/discussions", repo.item_endpoint(kind, number));
        note_entries(&repo.pages(account, &endpoint).await?)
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
        let endpoint = repo.repo_endpoint(&format!("repository/commits/{head}/statuses"));
        statuses(&repo.pages(account, &endpoint).await?)
    }

    async fn verdicts(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Vec<(String, Verdict)>> {
        let merge_request = repo.item_endpoint(ItemKind::Pr, number.get());
        let reviewers = Request::get(format!("{merge_request}/reviewers"));
        let approvals = Request::get(format!("{merge_request}/approvals"));
        let (reviewers, approvals) = tokio::try_join!(
            repo.send(account, &reviewers),
            repo.send(account, &approvals)
        )?;
        verdicts(&reviewers, &approvals)
    }
}

async fn view_details(
    repo: &ForgeRepo,
    account: &Account,
    kind: ItemKind,
    number: u64,
) -> Result<Details> {
    let value = repo.read_value(account, kind, number).await?;
    let current = repo.current(kind, number, &value)?;
    let open = current.item.state == ItemState::Open;
    let pr = current.item.pr.map(|pr| PrDetails {
        auto_merge: auto_merge(&value).filter(|_| open),
        reviewers: current.reviewers,
        ..PrDetails::new(pr.head, pr.base, pr.draft)
    });
    Ok(Details {
        number,
        title: current.item.title,
        state: current.item.state,
        author: username(&value["author"]),
        created_at: text(&value["created_at"]).unwrap_or_default(),
        labels: current.item.labels,
        assignees: current.item.assignees,
        milestone: current.item.milestone,
        body: current.body,
        pr,
        comments: None,
        reviews: None,
        reactions: Vec::new(),
        dependencies: None,
    })
}

fn auto_merge(merge_request: &Value) -> Option<AutoMerge> {
    let method = if merge_request["squash"] == true {
        MergeMethod::Squash
    } else {
        MergeMethod::Merge
    };
    (merge_request["merge_when_pipeline_succeeds"] == true).then_some(AutoMerge {
        method: Some(method),
    })
}

async fn view_discussion(
    repo: &ForgeRepo,
    account: &Account,
    kind: ItemKind,
    number: u64,
    details: &mut Details,
) -> Result<Option<Vec<Review>>> {
    let endpoint = format!("{}/discussions", repo.item_endpoint(kind, number));
    let (comments, mut reviews) = discussions(&repo.pages(account, &endpoint).await?);
    details.comments = Some(comments);
    if kind == ItemKind::Issue {
        return Ok(None);
    }
    let verdicts = GitLab
        .verdicts(repo, account, PullNumber::new(number))
        .await?;
    let decided = (verdicts.into_iter()).filter(|(_, verdict)| *verdict != Verdict::Commented);
    reviews.extend(decided.map(|(author, verdict)| Review {
        author,
        state: verdict.into(),
        submitted_at: String::new(),
        commit: None,
        body: String::new(),
        comments: Vec::new(),
    }));
    Ok(Some(reviews))
}

/// The notes of `discussions`. A discussion that starts on a line of the
/// diff is a thread of line comments.
fn note_entries(discussions: &[Value]) -> Result<Vec<(String, Entry)>> {
    let mut entries = Vec::new();
    for discussion in discussions {
        let notes: Vec<Value> = notes(discussion).into_iter().cloned().collect();
        let thread = (notes.first())
            .filter(|first| first["type"] == "DiffNote")
            .and_then(|first| first["id"].as_u64());
        entries.extend(review_fingerprints(
            &notes,
            &["body", "updated_at", "resolved"],
            |note| username(&note["author"]),
            |note| Some(ReviewPart::line(note["id"].as_u64()?, thread?)),
        )?);
    }
    Ok(entries)
}

/// Approvals outrank reviewers' states.
fn verdicts(reviewers: &Value, approvals: &Value) -> Result<Vec<(String, Verdict)>> {
    let mut verdicts = Vec::new();
    for reviewer in reviewers.as_array().context("reviewers are not a list")? {
        let verdict = match reviewer["state"].as_str() {
            Some("approved") => Verdict::Approved,
            Some("requested_changes") => Verdict::ChangesRequested,
            Some("reviewed") => Verdict::Commented,
            Some("unreviewed" | "unapproved" | "review_started") => continue,
            state => bail!("unknown GitLab reviewer state {state:?}"),
        };
        verdicts.push((username(&reviewer["user"]), verdict));
    }
    for approval in approvals["approved_by"]
        .as_array()
        .context("approvals have no approvers")?
    {
        verdicts.push((username(&approval["user"]), Verdict::Approved));
    }
    Ok(verdicts)
}

fn discussions(discussions: &[Value]) -> (Vec<Comment>, Vec<Review>) {
    let mut comments = Vec::new();
    let mut reviews = Vec::new();
    for discussion in discussions {
        let notes = notes(discussion);
        let Some(first) = notes.first() else { continue };
        if first["type"] == "DiffNote" {
            reviews.push(Review {
                author: username(&first["author"]),
                state: SubmittedReviewState::Commented,
                submitted_at: text(&first["created_at"]).unwrap_or_default(),
                commit: commit_field(&first["position"]["head_sha"]),
                body: String::new(),
                comments: notes
                    .iter()
                    .map(|note| {
                        review_comment(
                            note,
                            CommentId::new(first["id"].as_u64().unwrap_or_default()),
                        )
                    })
                    .collect(),
            });
        } else {
            comments.extend(notes.iter().map(|note| Comment {
                id: CommentId::new(note["id"].as_u64().unwrap_or_default()),
                post: None,
                author: username(&note["author"]),
                created_at: text(&note["created_at"]).unwrap_or_default(),
                body: text(&note["body"]).unwrap_or_default(),
                reactions: Vec::new(),
            }));
        }
    }
    (comments, reviews)
}

fn review_comment(note: &Value, thread: CommentId) -> ReviewComment {
    let position = &note["position"];
    ReviewComment {
        id: CommentId::new(note["id"].as_u64().unwrap_or_default()),
        post: None,
        thread,
        author: username(&note["author"]),
        created_at: text(&note["created_at"]).unwrap_or_default(),
        path: text(&position["new_path"])
            .or_else(|| text(&position["old_path"]))
            .unwrap_or_default(),
        line: position["new_line"]
            .as_u64()
            .or(position["old_line"].as_u64()),
        body: text(&note["body"]).unwrap_or_default(),
        resolved: note["resolved"].as_bool(),
        resolver: text(&note["resolved_by"]["username"]),
        reactions: Vec::new(),
    }
}

/// A failure the job is allowed counts as a warning, which does not fail the
/// PR's checks.
fn statuses(statuses: &[Value]) -> Result<Vec<HeadCheck>> {
    latest_statuses(statuses)?
        .into_iter()
        .map(|(name, status)| {
            let state = match status_state(&status["status"])? {
                CheckState::Failure if status["allow_failure"] == true => CheckState::Warning,
                state => state,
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
