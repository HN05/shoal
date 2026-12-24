use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;
use shoal_time::UnixTime;

use crate::transport::limits::{RateLimited, rate_limited};
use shoal_forge_types::{
    activity::status::CheckResult,
    ci::{
        check_state::{self, CheckState},
        job_failure::JobFailure,
    },
    items::{
        item::{Current, ItemState},
        link::LinkKind,
    },
    updates::{SnapshotKind, SnapshotState, Update, UpdateKind},
};

/// A reported failure stands this long after its source last failed, so a
/// source failing intermittently cannot end a wait on every poll.
const FAILURE_REPORT_INTERVAL: Duration = Duration::from_secs(600);

pub(crate) const MAX_LISTED_JOBS: usize = 10;

const MAX_JOB_TEXT: usize = 120;

const UPDATE_TESTS: usize = 3;

pub(crate) const DISCUSSION: &str = "discussion";

mod comments;
pub(crate) use comments::{Entry, verdict_entries};
mod commits;
mod details;
pub use details::{Edited, ItemDetails};
mod held;
mod review_sync;
pub(crate) use review_sync::ReviewPart;
pub use review_sync::ReviewSync;
mod watch;
pub use watch::WatchRecord;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Snapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) kind: Option<SnapshotKind>,
    #[serde(skip)]
    pub local_head_branch: Option<shoal_refs::BranchName>,
    #[serde(skip)]
    pub(crate) reported_comment_count: Option<u64>,
    pub(crate) comments: BTreeMap<String, Entry>,
    pub(crate) checks: BTreeMap<String, Check>,
    #[serde(default, with = "commits", skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub(crate) head: Option<CommitId>,
    #[serde(default, with = "commits", skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub(crate) base: Option<CommitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) merge_commit: Option<CommitId>,
    pub(crate) conflict: Option<bool>,
    #[serde(default)]
    pub(crate) conflict_at: MergeRevision,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) reported_conflict: Option<MergeRevision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) conflict_message: Option<String>,
    #[serde(skip)]
    pub(crate) conflict_exact: bool,
    /// A store keeps the state in a field of its own record, as
    /// [`Snapshot::with_state`] takes it.
    #[serde(skip)]
    pub(crate) state: Option<SnapshotState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) details: Option<ItemDetails>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) failed_jobs: Vec<FailedJob>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) finish: Option<String>,
    pub(crate) errors: BTreeMap<String, String>,
    #[serde(default)]
    pub(crate) reported: BTreeMap<String, UnixTime>,
    /// The comment sources that a migration added to the item's reads and
    /// no read recorded yet, whose first read reports no entry as new.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) unread_sources: BTreeSet<String>,
    #[serde(skip)]
    pub(crate) limited: Option<RateLimited>,
    #[serde(skip)]
    pub(crate) unread: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct FailedJob {
    pub(crate) name: String,
    #[serde(flatten)]
    pub(crate) failure: JobFailure,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct MergeRevision {
    #[serde(with = "commits")]
    #[schemars(with = "String")]
    pub(crate) head: Option<CommitId>,
    #[serde(with = "commits")]
    #[schemars(with = "String")]
    pub(crate) base: Option<CommitId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Check {
    pub(crate) name: String,
    #[serde(deserialize_with = "check_state::saved")]
    pub(crate) state: CheckState,
    pub(crate) revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HeadCheck {
    pub name: String,
    pub state: CheckState,
    pub description: Option<String>,
}

pub struct MergeCheck {
    pub head: CommitId,
    pub base: CommitId,
    pub conflict: Option<String>,
}

impl Snapshot {
    pub fn normalize(&mut self, previous: &Self, now: UnixTime) {
        if self.unread {
            self.keep_previous(previous);
        } else {
            self.retain_failed_checks(previous);
            self.retain_failed_dependencies(previous);
            self.schedule_conflict_reports(previous);
        }
        self.schedule_failure_reports(previous, now);
    }

    pub fn unread(&self) -> bool {
        self.unread
    }

    fn keep_previous(&mut self, previous: &Self) {
        *self = Self {
            kind: self.kind,
            errors: std::mem::take(&mut self.errors),
            unread: true,
            ..previous.clone()
        };
    }

    pub fn merge_check(check: Result<MergeCheck>) -> Self {
        let mut snapshot = Self::of(SnapshotKind::Branch, None);
        match check {
            Ok(check) => {
                snapshot.conflict = Some(check.conflict.is_some());
                snapshot.conflict_at = MergeRevision {
                    head: Some(check.head),
                    base: Some(check.base),
                };
                snapshot.conflict_message = check.conflict;
                snapshot.conflict_exact = true;
            }
            Err(error) => {
                snapshot
                    .errors
                    .insert("merge conflicts".into(), format!("{error:#}"));
            }
        }
        snapshot
    }

    /// A local merge check that could not run, as while its files stall:
    /// the previous observation stands and no source failed, since only
    /// time fixes it and the daemon tells the user.
    pub fn merge_check_put_off() -> Self {
        Self {
            unread: true,
            ..Self::of(SnapshotKind::Branch, None)
        }
    }

    pub fn changes(&self, next: &Self, url: &str) -> Vec<Update> {
        let mut updates = Vec::new();
        let mut emit = |kind, message, check| {
            updates.push(Update {
                url: url.into(),
                kind,
                message,
                delivery: String::new(),
                check,
                workspace: None,
            })
        };
        let seen = self.seen_comments(next);
        if let Some(summary) = comments::summary(&seen, &next.comments) {
            emit(
                UpdateKind::Comment,
                format!("{summary}; read them with shoal view {url}"),
                None,
            );
        }
        for notice in comments::notices(&seen, &next.comments) {
            emit(UpdateKind::Comment, notice.to_owned(), None);
        }
        for (id, check) in &next.checks {
            let reported = self
                .checks
                .get(id)
                .is_some_and(|seen| seen.same_result(check));
            if check.state.complete() && !reported {
                emit(
                    UpdateKind::CiCompleted,
                    format!("{}: {}", check.name, check.state),
                    Some(check.result()),
                );
            }
        }
        if let Some(message) = self.new_conflict(next) {
            emit(UpdateKind::MergeConflict, message, None);
        }
        if let (Some(seen), Some(details)) = (&self.details, &next.details)
            && let Some(summary) = seen.summary(details)
        {
            emit(UpdateKind::Edited, summary, None);
        }
        if let Some((kind, message)) = self.state_change(next, url) {
            emit(kind, message, None);
        }
        for (source, error) in &next.errors {
            if self.should_report_failure(next, source, error) {
                emit(
                    UpdateKind::LookupFailed,
                    format!("{source} lookup failed: {error}"),
                    None,
                );
            }
        }
        updates
    }

    fn state_change(&self, next: &Self, url: &str) -> Option<(UpdateKind, String)> {
        use SnapshotState::*;
        if next.state == self.state && !self.finished_again(next) {
            return None;
        }
        let change = match (next.kind, next.state?) {
            (Some(SnapshotKind::Issue), Closed) => (UpdateKind::Closed, "Issue closed".into()),
            (Some(SnapshotKind::Pr), Closed) => {
                (UpdateKind::Closed, "PR closed without merging".into())
            }
            (_, Open) if self.state == Some(Closed) => {
                (UpdateKind::Reopened, "Item reopened".into())
            }
            (_, Merged) => (UpdateKind::Merged, "PR merged".into()),
            (_, state @ (Failed | Finished | Cancelled)) => (
                UpdateKind::CiCompleted,
                format!(
                    "Run {state}{}; read it with shoal view {url}",
                    failed_jobs_text(&next.failed_jobs)
                ),
            ),
            _ => return None,
        };
        Some(change)
    }

    /// A rerun between two reads leaves the run in one state.
    fn finished_again(&self, next: &Self) -> bool {
        self.run_finished() && next.run_finished() && self.finish_changed(next)
    }

    fn finish_changed(&self, next: &Self) -> bool {
        self.finish.is_some() && next.finish != self.finish
    }

    pub(crate) fn same_finish(&self, known: &Self) -> bool {
        known.run_finished() && self.finish.is_some() && known.finish == self.finish
    }

    pub(crate) fn keep_failure(&mut self, known: &Self) {
        self.state = known.state;
        self.failed_jobs = known.failed_jobs.clone();
    }

    pub fn run_finished(&self) -> bool {
        matches!(
            self.state,
            Some(SnapshotState::Failed | SnapshotState::Finished | SnapshotState::Cancelled)
        )
    }

    pub fn concluded(&self) -> bool {
        matches!(
            self.state,
            Some(SnapshotState::Merged | SnapshotState::Closed)
        )
    }

    pub fn activity_ended(&self, done: bool) -> bool {
        done && (self.concluded() || self.run_finished())
    }

    pub fn merged_at(&self, head: &CommitId) -> bool {
        self.state == Some(SnapshotState::Merged) && self.head.as_ref() == Some(head)
    }

    fn new_conflict(&self, next: &Self) -> Option<String> {
        let reported = next.reported_conflict.as_ref()?;
        if let Some(message) = &next.conflict_message {
            return (self.reported_message() != Some(message)).then(|| message.clone());
        }
        if self.reported_conflict.as_ref() == Some(reported) {
            return None;
        }
        Some(
            match &self.reported_conflict {
                Some(previous) if previous.head != reported.head => {
                    "PR still has merge conflicts after the push"
                }
                Some(_) => "PR has merge conflicts with new commits on its base branch",
                None => "PR has merge conflicts",
            }
            .into(),
        )
    }

    /// A local check's conflict that keeps its files is the same conflict
    /// whatever commits it was seen at.
    fn reported_message(&self) -> Option<&String> {
        self.reported_conflict
            .as_ref()
            .and(self.conflict_message.as_ref())
    }

    /// A conflict counts as reported once two polls in a row see it at the same
    /// head and base, since right after a push or base change the forge may
    /// still show its result for the previous commits, or report a PR it is
    /// still checking as not mergeable. An exact observation counts at once.
    fn schedule_conflict_reports(&mut self, previous: &Self) {
        if self.conflict.is_none() {
            self.conflict = previous.conflict;
            self.conflict_at = previous.conflict_at.clone();
            self.reported_conflict = previous.reported_conflict.clone();
            self.conflict_message = previous.conflict_message.clone();
            return;
        }
        let confirmed = self.conflict_exact
            || (previous.conflict == Some(true) && previous.conflict_at == self.conflict_at);
        self.reported_conflict = match self.conflict {
            Some(false) => None,
            _ if confirmed => Some(self.conflict_at.clone()),
            _ => previous.reported_conflict.clone(),
        };
    }

    /// The comments `next` reports no change of: those this snapshot
    /// recorded, and `next`'s of the sources it has not read yet.
    fn seen_comments(&self, next: &Self) -> std::borrow::Cow<'_, BTreeMap<String, Entry>> {
        if self.unread_sources.is_empty() {
            return std::borrow::Cow::Borrowed(&self.comments);
        }
        let mut seen = self.comments.clone();
        let unread = (next.comments.iter()).filter(|(key, _)| {
            (key.split_once(':')).is_some_and(|(source, _)| self.unread_sources.contains(source))
        });
        seen.extend(unread.map(|(key, entry)| (key.clone(), entry.clone())));
        std::borrow::Cow::Owned(seen)
    }

    fn retain_failed_checks(&mut self, previous: &Self) {
        if self.errors.contains_key("CI") {
            self.checks = previous.checks.clone();
        }
        self.unread_sources = (previous.unread_sources.iter())
            .filter(|source| self.errors.contains_key(*source))
            .cloned()
            .collect();
        for source in self.errors.keys() {
            let prefix = format!("{source}:");
            self.comments.extend(
                previous
                    .comments
                    .iter()
                    .filter(|(key, _)| key.starts_with(&prefix))
                    .map(|(key, comment)| (key.clone(), comment.clone())),
            );
        }
    }

    pub(crate) fn adopt_authored(&mut self, next: &Self, authored: &mut BTreeSet<String>) {
        authored.retain(|key| match next.comments.get(key) {
            Some(comment)
                if self.comments.get(key).map(|seen| &seen.fingerprint)
                    != Some(&comment.fingerprint) =>
            {
                self.comments.insert(key.clone(), comment.clone());
                false
            }
            _ => true,
        });
    }

    pub fn state(&self) -> Option<SnapshotState> {
        self.state
    }

    pub fn with_state(mut self, state: Option<SnapshotState>) -> Self {
        self.state = state;
        self
    }

    /// Leaves out the state and what only the lookup's caller reads, so a store
    /// that holds the snapshot in memory reads back what it reads after a
    /// restart.
    pub fn kept(&self) -> Self {
        Self {
            conflict_exact: false,
            local_head_branch: None,
            state: None,
            limited: None,
            unread: false,
            comments: (self.comments.iter())
                .map(|(key, entry)| (key.clone(), entry.clone().with_body(None)))
                .collect(),
            ..self.clone()
        }
    }

    pub(crate) fn before_first_read(&self) -> bool {
        self.kind.is_none()
    }

    pub fn title(&self) -> Option<&str> {
        (self.details.as_ref()).map(|details| details.title.as_str())
    }

    pub fn labels(&self) -> &[String] {
        (self.details.as_ref()).map_or(&[], |details| &details.labels)
    }

    pub fn draft(&self) -> Option<bool> {
        self.details.as_ref()?.draft
    }

    pub fn draft_changed(&self, next: &Self) -> bool {
        matches!((&self.details, &next.details), (Some(seen), Some(details)) if seen.draft_changed(details))
    }

    pub fn assignee_removed(&self, next: &Self) -> bool {
        matches!((&self.details, &next.details), (Some(seen), Some(details)) if seen.assignee_removed(details))
    }

    pub fn head(&self) -> Option<&CommitId> {
        self.head.as_ref()
    }

    pub fn merge_commit(&self) -> Option<&CommitId> {
        self.merge_commit.as_ref()
    }

    pub fn base_branch(&self) -> Option<&shoal_refs::BranchName> {
        (self.details.as_ref()).and_then(|details| details.base.as_ref())
    }

    pub fn head_checks(&self) -> impl Iterator<Item = CheckResult> {
        self.checks
            .values()
            .filter(|check| (self.head.as_ref()).is_none_or(|head| check.ran_on(head)))
            .map(Check::result)
    }

    pub fn errors(&self) -> impl Iterator<Item = (&str, &str)> {
        self.errors
            .iter()
            .map(|(source, error)| (source.as_str(), error.as_str()))
    }

    /// The author and text of each comment whose text this read holds.
    pub fn comment_texts(&self) -> impl Iterator<Item = (&str, &str)> {
        (self.comments.values())
            .filter_map(|entry| Some((entry.author.as_str(), entry.body.as_deref()?)))
    }

    /// Has each comment that `tell` gives a notice for, from its author and
    /// text, reported once new by that notice instead of in the count of new
    /// comments.
    pub fn tell_comments(&mut self, mut tell: impl FnMut(&str, &str) -> Option<String>) {
        for entry in self.comments.values_mut() {
            if let Some(body) = &entry.body {
                entry.notice = tell(&entry.author, body);
            }
        }
    }

    pub fn head_conflict(&self) -> Option<bool> {
        let covers = |observed: &Option<CommitId>, current: &Option<CommitId>| {
            current.is_none() || observed == current
        };
        self.conflict.filter(|_| {
            covers(&self.conflict_at.head, &self.head) && covers(&self.conflict_at.base, &self.base)
        })
    }

    /// The head and base of a conflict the forge reported that no exact
    /// observation settled yet. A trial merge of those commits can settle it,
    /// since Forgejo shows a PR it is still checking as not mergeable.
    pub fn unsettled_conflict(&self) -> Option<(&CommitId, &CommitId)> {
        if self.conflict != Some(true) || self.conflict_exact {
            return None;
        }
        Some((
            self.conflict_at.head.as_ref()?,
            self.conflict_at.base.as_ref()?,
        ))
    }

    /// Takes the result of a trial merge of [`Self::unsettled_conflict`]'s
    /// commits as an exact observation.
    pub fn settle_conflict(&mut self, conflicts: bool) {
        self.conflict = Some(conflicts);
        self.conflict_exact = true;
    }

    pub fn conflict_reported_at(&self, head: &CommitId) -> bool {
        (self.reported_conflict.as_ref())
            .is_some_and(|reported| reported.head.as_ref() == Some(head))
    }

    pub fn checks_pending(&self) -> bool {
        self.checks.values().any(|check| !check.state.complete())
    }

    pub fn adopt_state(&mut self, state: Option<SnapshotState>) {
        self.state = state;
    }

    /// Reports a source's failures once per outage, since each repeat would only
    /// wake an idle agent with nothing new: an outage varies its error, and a
    /// source that passes between failures has not recovered.
    fn schedule_failure_reports(&mut self, previous: &Self, now: UnixTime) {
        self.reported = (previous.reported.iter())
            .filter(|(_, failed)| now.duration_since(**failed) < FAILURE_REPORT_INTERVAL)
            .map(|(source, failed)| (source.clone(), *failed))
            .collect();
        for source in self.errors.keys() {
            self.reported.insert(source.clone(), now);
        }
    }

    fn should_report_failure(&self, next: &Self, source: &str, error: &str) -> bool {
        if next.kind == Some(SnapshotKind::Branch) {
            return self.errors.get(source).map(String::as_str) != Some(error);
        }
        match (self.reported.get(source), next.reported.get(source)) {
            (Some(last), Some(now)) => now.duration_since(*last) >= FAILURE_REPORT_INTERVAL,
            (last, _) => last.is_none(),
        }
    }

    pub(crate) fn comment_count(&self) -> u64 {
        self.reported_comment_count
            .unwrap_or(self.comments.len() as u64)
    }

    pub(crate) fn record_comments(&mut self, source: &str, result: Result<Vec<(String, Entry)>>) {
        match result {
            Ok(comments) => {
                self.comments.extend(
                    comments
                        .into_iter()
                        .map(|(id, comment)| (format!("{source}:{id}"), comment)),
                );
            }
            Err(error) => self.record_error(source, error),
        }
    }

    fn record_error(&mut self, source: &str, error: anyhow::Error) {
        match rate_limited(&error) {
            Some(limit) => self.limited = Some(limit.clone()),
            None => {
                self.errors.insert(source.into(), format!("{error:#}"));
            }
        }
    }

    pub(crate) fn complete(mut self) -> Result<Self> {
        match self.limited.take() {
            Some(limit) => Err(limit.into()),
            None => Ok(self),
        }
    }
}

/// The names and clauses are cut so the update fits a protocol frame
/// however many jobs failed.
fn failed_jobs_text(jobs: &[FailedJob]) -> String {
    if jobs.is_empty() {
        return String::new();
    }
    let mut listed = jobs
        .iter()
        .take(MAX_LISTED_JOBS)
        .map(failed_job_text)
        .collect::<Vec<_>>();
    if jobs.len() > MAX_LISTED_JOBS {
        listed.push(format!("and {} more", jobs.len() - MAX_LISTED_JOBS));
    }
    format!(": {}", listed.join(", "))
}

fn failed_job_text(job: &FailedJob) -> String {
    let name = shoal_text::cut_bytes(job.name.clone(), MAX_JOB_TEXT);
    let clauses = job.failure.clauses(UPDATE_TESTS, MAX_JOB_TEXT);
    match clauses.is_empty() {
        true => name,
        false => format!("{name} ({})", clauses.join("; ")),
    }
}

/// A forge sends an empty description for a check without one.
pub(crate) fn check_description(description: &serde_json::Value) -> Option<String> {
    (description.as_str())
        .filter(|description| !description.is_empty())
        .map(str::to_owned)
}

pub(crate) fn id_text(id: &serde_json::Value) -> String {
    match id {
        serde_json::Value::String(id) => id.clone(),
        id => id.to_string(),
    }
}

pub(crate) fn activity_key(source: &str, id: &serde_json::Value) -> String {
    format!("{source}:{}", id_text(id))
}

pub(crate) const COMMENT_KEY: (&str, &str) = (DISCUSSION, "id");

pub(crate) fn posted_key(
    (source, field): (&str, &str),
    response: &serde_json::Value,
) -> Option<String> {
    response
        .get(field)
        .filter(|id| id.is_string() || id.is_number())
        .map(|id| activity_key(source, id))
}

pub(crate) fn discussion_key(id: &serde_json::Value) -> String {
    activity_key(DISCUSSION, id)
}

impl Snapshot {
    pub(crate) fn of(kind: SnapshotKind, state: Option<SnapshotState>) -> Self {
        Self {
            kind: Some(kind),
            state,
            ..Self::default()
        }
    }

    pub fn failed_elsewhere(kind: LinkKind, errors: BTreeMap<String, String>) -> Self {
        Self {
            errors,
            unread: true,
            ..Self::of(kind.into(), None)
        }
    }

    pub fn unread_item(kind: LinkKind, error: &anyhow::Error) -> Self {
        Self {
            errors: BTreeMap::from([(kind.noun().into(), format!("{error:#}"))]),
            unread: true,
            ..Self::of(kind.into(), None)
        }
    }

    pub(crate) fn pull(repo: &shoal_forge_types::ForgeRepo, current: &Current) -> Self {
        Self {
            local_head_branch: current.local_head_branch(repo),
            ..Self::item(current)
        }
    }

    pub(crate) fn item(current: &Current) -> Self {
        let item = &current.item;
        Self {
            details: Some(ItemDetails::of(current)),
            reported_comment_count: current.comments,
            merge_commit: current.merge_commit.clone(),
            ..Self::of(item.kind.into(), Some(item.state.into()))
        }
    }

    pub(crate) fn record_checks(&mut self, pull: &Current, checks: Result<Vec<HeadCheck>>) {
        self.record_revision(pull);
        self.replace_checks(checks);
    }

    pub(crate) fn replace_checks(&mut self, checks: Result<Vec<HeadCheck>>) {
        let head = self
            .head
            .as_ref()
            .map_or_else(String::new, CommitId::to_string);
        let checks = checks.map(|checks| {
            checks
                .into_iter()
                .map(|check| {
                    let entry = Check {
                        state: check.state,
                        name: check.name.clone(),
                        revision: head.clone(),
                        description: check.description,
                    };
                    (check.name, entry)
                })
                .collect()
        });
        self.replace_keyed_checks(checks);
    }

    pub(crate) fn record_keyed_checks(
        &mut self,
        pull: &Current,
        checks: Result<Vec<(String, Check)>>,
    ) {
        self.record_revision(pull);
        self.replace_keyed_checks(checks);
    }

    fn record_revision(&mut self, pull: &Current) {
        self.head = pull.head_sha.clone();
        self.base = pull.base_sha.clone();
        self.conflict = match pull.item.state {
            ItemState::Open => pull.conflict,
            ItemState::Merged | ItemState::Closed => Some(false),
        };
        self.conflict_at = MergeRevision {
            head: pull.head_sha.clone(),
            base: pull.base_sha.clone(),
        };
    }

    pub(crate) fn replace_keyed_checks(&mut self, checks: Result<Vec<(String, Check)>>) {
        self.errors.remove("CI");
        match checks {
            Ok(checks) => self.checks = checks.into_iter().collect(),
            Err(error) => self.record_error("CI", error),
        }
    }

    pub(crate) fn check_results(&self) -> Vec<CheckResult> {
        self.checks.values().map(Check::result).collect()
    }
}

impl Check {
    fn result(&self) -> CheckResult {
        CheckResult {
            name: self.name.clone(),
            result: self.state,
            description: self.description.clone(),
        }
    }

    /// Whether `other` reports the same result of the same run, whatever its
    /// description says, so that a status reposted with a new description
    /// reports no new result.
    fn same_result(&self, other: &Self) -> bool {
        self.name == other.name && self.state == other.state && self.revision == other.revision
    }

    pub(crate) fn described(self, description: &serde_json::Value) -> Self {
        Self {
            description: check_description(description),
            ..self
        }
    }

    pub(crate) fn run_revision(head: &str, run: &str) -> String {
        format!("{}:{run}", serde_json::Value::from(head))
    }

    fn ran_on(&self, head: &CommitId) -> bool {
        let run = Self::run_revision(head.as_str(), "");
        self.revision == head.as_str() || self.revision.starts_with(&run)
    }
}

#[cfg(test)]
mod tests;
