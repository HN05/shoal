//! The `review` threads of reviews. Each operation runs in the review's own
//! transaction and tells no one, since the review's one alert names its
//! threads; the review runs what [`changed`] says follows.
use std::collections::BTreeSet;

use anyhow::{Context as _, Result};
use shoal_daemon_base::signals::Wake;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{code::CodeAt, reviews::Severity};
use shoal_protocol::{
    item_numbers::ItemNumber,
    reviews::ReviewId,
    threads::{
        Finding, MAX_POST_LEN, NewPost, OutcomeKind, Sender, Side, Thread, ThreadKind, ThreadSpace,
    },
    validate::MAX_MESSAGE_LEN,
};
use shoal_refs::CommitId;
use shoal_store::{Key, Read, State, Write};

use super::records::{self, Author, NewRecord, NewThread, Opener};
use super::stored::{self, StoredThread};
use crate::{
    code::NewCode,
    follow_ups::{FollowUp, FollowUps},
    model::Workspace,
};

/// What follows a change of the threads of a review of `workspace`: the
/// waits for a post wake, and the versions of the code they point at are
/// kept.
pub fn changed(workspace: &Workspace) -> FollowUps {
    let spaces = BTreeSet::from([workspace.id.clone()]);
    let kept = FollowUp::KeepCodeVersions(workspace.repository_id().clone(), spaces);
    FollowUps::wake(Wake::Threads).then(kept)
}

/// A finding of a reviewer's review, whose thread the reviewer in the space
/// `reviewer` opens in the reviewed workspace, `workspace`, held by that
/// workspace, or by the user when it is the reviewer's own, as for a PR
/// reviewed without a workspace.
pub struct FindingThread<'a> {
    pub review: ReviewId,
    pub reviewer: &'a SpaceId,
    pub workspace: &'a SpaceId,
    pub severity: Severity,
    pub title: &'a str,
    pub body: &'a str,
    /// Where the finding is in the reviewed commit.
    pub code: Vec<FindingCode<'a>>,
}

/// Where a finding is in the reviewed commit `commit`: its file, lines and
/// the blob of the file there, and the snippet of its lines.
pub struct FindingCode<'a> {
    pub commit: &'a CommitId,
    pub at: &'a CodeAt,
    pub snippet: Option<&'a str>,
}

/// Open the `review` thread of `finding` from its reviewer, numbered in the
/// reviewed workspace, its title the thread's name and its body the opening
/// post, pointing at its code, holding its posts until its review is
/// submitted; the thread's record ID.
pub fn open(tx: &Write<'_>, finding: &FindingThread<'_>) -> Result<i64> {
    let name = shoal_text::cut_bytes(one_line(finding.title), MAX_MESSAGE_LEN);
    let reviewer = records::thread_space(&tx.read(), finding.reviewer)?;
    let holder = (finding.workspace != finding.reviewer)
        .then(|| ThreadSpace::here(finding.workspace.clone()));
    let new = NewThread {
        kind: ThreadKind::Review,
        finding: Some(Finding {
            severity: Some(finding.severity),
            review: Some(finding.review),
            reviewer: true,
        }),
        held: true,
        name: &name,
        opener: Opener::Space(&reviewer),
        space_id: finding.workspace,
        holder: holder.as_ref(),
    };
    let id = records::insert_thread(tx, &new)?;
    let code = (finding.code.iter())
        .map(|code| finding_code(&tx.read(), finding.workspace, code))
        .collect::<Result<Vec<_>>>()?;
    let body = match post_text(finding.body) {
        body if body.trim().is_empty() => name.clone(),
        body => body,
    };
    record_reviewer_post(tx, id, &reviewer, &body, &code)?;
    Ok(id)
}

/// A comment of someone's review on the forge, whose thread the user opens
/// for its author in the reviewed workspace, which holds it.
pub struct ForgeComment<'a> {
    pub review: ReviewId,
    pub workspace: &'a SpaceId,
    /// Who wrote it on the forge.
    pub author: &'a str,
    pub body: &'a str,
    /// The opening post, which names its author.
    pub post: &'a str,
    /// Where it is in the reviewed commit.
    pub code: Vec<FindingCode<'a>>,
}

/// Open the `review` thread of `comment` for the user, numbered in the
/// reviewed workspace, named for the body's first line and opened with its
/// post; the thread's record ID.
pub fn open_forge_comment(tx: &Write<'_>, comment: &ForgeComment<'_>) -> Result<i64> {
    let first = comment.body.lines().find(|line| !line.trim().is_empty());
    let name = shoal_text::cut_bytes(one_line(first.unwrap_or(comment.author)), MAX_MESSAGE_LEN);
    let holder = ThreadSpace::here(comment.workspace.clone());
    let new = NewThread {
        kind: ThreadKind::Review,
        finding: Some(Finding {
            severity: None,
            review: Some(comment.review),
            reviewer: false,
        }),
        held: false,
        name: &name,
        opener: Opener::User,
        space_id: comment.workspace,
        holder: Some(&holder),
    };
    let id = records::insert_thread(tx, &new)?;
    let code = (comment.code.iter())
        .map(|code| finding_code(&tx.read(), comment.workspace, code))
        .collect::<Result<Vec<_>>>()?;
    let post = NewPost {
        text: comment.post.to_owned(),
        ..NewPost::default()
    };
    let new = NewRecord {
        thread: id,
        author: Author {
            side: Some(Side::Opener),
            sender: Sender::User,
            space: None,
        },
        post: &post,
        files: &[],
        code: &code,
        in_chat: false,
        forwards: None,
        invited: &[],
    };
    records::insert_post(tx, &new)?;
    Ok(id)
}

/// The reference to `code` the opening post of a finding's thread makes, in
/// the worktree of the workspace `workspace` that holds it.
fn finding_code(db: &Read<'_>, workspace: &SpaceId, code: &FindingCode<'_>) -> Result<NewCode> {
    let named = (shoal_store::spaces::named(db.state(), workspace))
        .with_context(|| format!("no space {workspace}"))?;
    let (space_name, repository_id) = (named.name, named.repository);
    Ok(NewCode {
        space_id: workspace.clone(),
        space_name,
        repository_id: repository_id.context("a workspace belongs to a repository")?,
        commit: Some(code.commit.clone()),
        at: code.at.clone(),
        snippet: code.snippet.map(str::to_owned),
    })
}

/// The record ID of the thread `number` when it is a finding the workspace
/// `workspace` holds resolved `fixed`, which a later review may reopen.
pub fn fixed_finding(
    read: &Read<'_>,
    workspace: &SpaceId,
    number: ItemNumber,
) -> Result<Option<i64>> {
    let thread = records::by_number(read, number)?;
    Ok(thread
        .filter(|thread| is_fixed_finding(thread, workspace))
        .map(|thread| thread.id))
}

/// Reopen the thread `id` with a post from the reviewer in the space
/// `reviewer` saying `why`, while it is a finding of the workspace
/// `workspace` resolved `fixed`; whether it did.
pub fn reopen(
    tx: &Write<'_>,
    (workspace, reviewer): (&SpaceId, &SpaceId),
    id: i64,
    why: &str,
) -> Result<bool> {
    if !is_fixed_finding(&records::reread(tx, id)?, workspace) {
        return Ok(false);
    }
    records::set_resolution(tx, id, None)?;
    let text = format!(
        "A later review found this still present: {}",
        post_text(why)
    );
    let reviewer = records::thread_space(&tx.read(), reviewer)?;
    record_reviewer_post(tx, id, &reviewer, &text, &[])?;
    Ok(true)
}

/// Whether `thread` is a finding of the workspace `workspace`, numbered in
/// it, resolved `fixed`.
fn is_fixed_finding(thread: &Thread, workspace: &SpaceId) -> bool {
    let fixed = (thread.resolution.as_ref())
        .is_some_and(|resolution| resolution.outcome.kind() == OutcomeKind::Fixed);
    is_finding(thread) && fixed && thread.space_id == *workspace
}

/// Whether `thread` is a finding of a reviewer, whose holder settles it: a
/// `review` thread a reviewer agent raised, or Shoal's earlier reviewer.
pub fn is_finding(thread: &Thread) -> bool {
    let reviewer = thread.finding.is_some_and(|finding| finding.reviewer);
    thread.kind == ThreadKind::Review && (reviewer || thread.opener == Sender::Shoal)
}

/// Delete the threads of review `review`, which its writer cancelled while
/// it was pending.
pub fn drop_of_review(tx: &Write<'_>, review: ReviewId) -> Result<()> {
    let state = tx.state();
    let ids: Vec<i64> = (of_review_stored(&state, review))
        .map(|thread| thread.id)
        .collect();
    records::delete(tx, &ids)
}

/// The records of the threads review `review` opened, oldest first.
fn of_review_stored(state: &State, review: ReviewId) -> impl Iterator<Item = &StoredThread> {
    stored::find(state, &stored::BY_REVIEW, &Key::new(review.0.to_string()))
}

/// Let the threads of review `review`, which its writer submitted, post as
/// any thread does.
pub fn release_of_review(tx: &Write<'_>, review: ReviewId) -> Result<()> {
    let read = tx.read();
    let held = of_review_stored(read.state(), review).filter(|thread| thread.held);
    let held = records::query(&read, held)?;
    records::release(tx, &held)
}

/// The threads review `review` opened, oldest first.
pub fn of_review(read: &Read<'_>, review: ReviewId) -> Result<Vec<Thread>> {
    records::query(read, of_review_stored(read.state(), review))
}

/// The threads whose records are `ids`, in that order.
pub fn by_ids(read: &Read<'_>, ids: &[i64]) -> Result<Vec<Thread>> {
    let selected = ids.iter().filter_map(|id| stored::get(read.state(), *id));
    let mut threads = records::query(read, selected)?;
    threads.sort_by_key(|thread| ids.iter().position(|id| *id == thread.id));
    Ok(threads)
}

/// Record a post from `reviewer`, on the opener's side, in the thread `id`
/// with `text` pointing at `code`, without delivering it.
fn record_reviewer_post(
    tx: &Write<'_>,
    id: i64,
    reviewer: &ThreadSpace,
    text: &str,
    code: &[NewCode],
) -> Result<()> {
    let post = NewPost {
        text: text.to_owned(),
        ..NewPost::default()
    };
    let new = NewRecord {
        thread: id,
        author: Author {
            side: Some(Side::Opener),
            sender: Sender::Space,
            space: Some(reviewer),
        },
        post: &post,
        files: &[],
        code,
        in_chat: false,
        forwards: None,
        invited: &[],
    };
    records::insert_post(tx, &new)?;
    Ok(())
}

/// `text` on one line, as a thread's name takes it.
fn one_line(text: &str) -> String {
    let text: String = (text.chars())
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    text.trim().to_owned()
}

/// `text` as a post takes it: lines without other control characters, as
/// long as a post may be.
fn post_text(text: &str) -> String {
    let text: String = (text.chars())
        .map(|c| match c {
            '\t' => ' ',
            c if c.is_control() && c != '\n' => ' ',
            c => c,
        })
        .collect();
    shoal_text::cut_bytes(text.trim().to_owned(), MAX_POST_LEN)
}
