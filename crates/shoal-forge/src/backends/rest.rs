use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde_json::Value;

use crate::{
    activity::{
        Activity,
        status::{StatusRecords, Statuses, Verdict},
    },
    items::{dependency::DependencyRequests, item::ItemRequests},
    transport::{
        account::Account,
        backend::{Backend, LoginHint},
    },
    updates::{DISCUSSION, Entry, HeadCheck, ReviewPart, Snapshot, verdict_entries},
};
use shoal_forge_types::{
    ForgeRepo,
    activity::status::PrStatus,
    items::{
        item::{Current, ItemState},
        link::ItemKind,
        reference::ItemRef,
    },
    numbers::{IssueNumber, PullNumber},
};

pub(crate) mod list;

/// What a PR's reviews hold, as entries: the reviews, and the line comments
/// the discussion leaves out.
pub(crate) struct ReviewActivity {
    pub reviews: Result<Vec<(String, Entry)>>,
    pub lines: Result<Vec<(String, Entry)>>,
}

pub(crate) trait RestReads: Backend {
    /// Every page: a comment missing from the set reads as deleted.
    async fn discussion(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        kind: ItemKind,
        number: u64,
    ) -> Result<Vec<(String, Entry)>>;

    /// By default inline comments are part of the discussion and verdicts have
    /// no ID, so each reviewer's verdicts are one entry.
    async fn review_activity(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> ReviewActivity {
        let verdicts = self.verdicts(repo, account, number).await;
        ReviewActivity {
            reviews: verdicts.map(|verdicts| {
                verdict_entries(
                    verdicts
                        .into_iter()
                        .map(|(reviewer, verdict)| (reviewer, format!("{verdict:?}"))),
                )
            }),
            lines: Ok(Vec::new()),
        }
    }

    async fn checks(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
        head: Option<&shoal_refs::CommitId>,
    ) -> Result<Vec<HeadCheck>>;

    async fn verdicts(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Vec<(String, Verdict)>>;
}

impl<T: RestReads> Activity for T {
    async fn refresh_checks(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
        snapshot: &mut Snapshot,
    ) {
        let checks = self.checks(repo, account, number, snapshot.head()).await;
        snapshot.replace_checks(checks);
    }

    async fn issue_activity(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Snapshot> {
        async {
            let (issue, discussion, blocked_by) = tokio::join!(
                repo.read(account, ItemKind::Issue, number.get()),
                self.discussion(repo, account, ItemKind::Issue, number.get()),
                repo.issue_dependencies(account, number),
            );
            let mut snapshot = Snapshot::item(&issue?);
            snapshot.record_comments(DISCUSSION, discussion);
            snapshot.record_blocked_by(blocked_by);
            Ok::<_, anyhow::Error>(snapshot)
        }
        .await
        .hint_login(self)
    }

    async fn pr_activity(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Snapshot> {
        let pull = read_pull(repo, account, number).await?;
        let (discussion, reviews, checks) = tokio::join!(
            self.discussion(repo, account, ItemKind::Pr, number.get()),
            self.review_activity(repo, account, number),
            CheckRead::Activity.read(
                pull.item.state,
                self.checks(repo, account, number, pull.head_sha.as_ref())
            ),
        );
        let mut snapshot = Snapshot::pull(repo, &pull);
        snapshot.record_comments(DISCUSSION, discussion);
        snapshot.record_comments("reviews", reviews.reviews);
        snapshot.record_comments("inline", reviews.lines);
        if let Some(checks) = checks {
            snapshot.record_checks(&pull, checks);
        }
        Ok(snapshot)
    }
}

impl<T: RestReads> Statuses for T {
    async fn pr_status(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
        pull_ref: &ItemRef,
    ) -> Result<PrStatus> {
        async {
            let pull = repo.read(account, ItemKind::Pr, number.get()).await?;
            let (checks, verdicts) = tokio::join!(
                CheckRead::Status.read(
                    pull.item.state,
                    self.checks(repo, account, number, pull.head_sha.as_ref())
                ),
                self.verdicts(repo, account, number),
            );
            let mut status = PrStatus::new(pull_ref.clone(), Some(pull.item.state));
            if let Some(checks) = checks {
                let mut snapshot = Snapshot::default();
                snapshot.record_checks(&pull, checks);
                status.record_snapshot(snapshot);
            }
            status.record_reviews(verdicts);
            Ok::<_, anyhow::Error>(status)
        }
        .await
        .hint_login(self)
    }
}

pub(crate) fn latest_by_key<K: Ord, O: Ord, T>(
    items: impl IntoIterator<Item = (K, O, T)>,
) -> Vec<T> {
    let mut latest = BTreeMap::<K, (O, T)>::new();
    for (key, order, item) in items {
        if latest.get(&key).is_none_or(|(newest, _)| *newest < order) {
            latest.insert(key, (order, item));
        }
    }
    latest.into_values().map(|(_, item)| item).collect()
}

pub(crate) enum CheckRead {
    Activity,
    Status,
}

impl CheckRead {
    pub(crate) async fn read<T>(
        self,
        state: ItemState,
        checks: impl Future<Output = Result<T>>,
    ) -> Option<Result<T>> {
        match (self, state) {
            (_, ItemState::Open) | (Self::Activity, ItemState::Merged) => Some(checks.await),
            (_, ItemState::Closed) | (Self::Status, ItemState::Merged) => None,
        }
    }
}

pub(crate) async fn read_pull(
    repo: &ForgeRepo,
    account: &Account,
    number: PullNumber,
) -> Result<Current> {
    repo.read(account, ItemKind::Pr, number.get())
        .await
        .hint_login(&repo.kind())
}

pub(crate) fn fingerprints(
    items: &[Value],
    fields: &[&str],
    author: fn(&Value) -> String,
) -> Result<Vec<(String, Entry)>> {
    review_fingerprints(items, fields, author, |_| None)
}

/// [`fingerprints`] of entries that `part` says are parts of a PR's
/// reviews.
pub(crate) fn review_fingerprints(
    items: &[Value],
    fields: &[&str],
    author: fn(&Value) -> String,
    part: impl Fn(&Value) -> Option<ReviewPart>,
) -> Result<Vec<(String, Entry)>> {
    items
        .iter()
        .map(|item| {
            let id = item.get("id").context("comment or review has no ID")?;
            let fields: serde_json::Map<String, Value> = fields
                .iter()
                .map(|field| ((*field).to_owned(), item[*field].clone()))
                .collect();
            let fingerprint = Value::from(fields).to_string();
            Ok((
                crate::updates::id_text(id),
                Entry::new(fingerprint, author(item))
                    .of_review(part(item))
                    .with_body(item["body"].as_str().map(str::to_owned)),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests;
