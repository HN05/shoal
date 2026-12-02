//! The family of every forge but GitHub, which read activity and status the
//! same way through their REST APIs. Each member implements [`RestReads`]
//! for what it reads its own way and gets [`Activity`] and [`Statuses`]
//! from it.
use std::collections::BTreeMap;

use anyhow::{Context, Result};
use futures_util::{StreamExt, TryStreamExt};
use serde_json::Value;

use crate::{
    activity::{
        Activity,
        status::{StatusRecords, Statuses, Verdict},
    },
    items::{
        ItemShapes,
        dependency::DependencyRequests,
        item::{ItemRequests, ItemSteps},
    },
    transport::{
        account::Account,
        api::TransportRequests,
        backend::{Backend, LoginHint},
    },
    updates::{DISCUSSION, Entry, HeadCheck, Snapshot, verdict_entries},
};
use shoal_forge_types::{
    ForgeRepo,
    activity::status::PrStatus,
    items::{
        item::{Current, Item, ItemState},
        link::ItemKind,
        list::Search,
        reference::ItemRef,
    },
    numbers::{IssueNumber, PullNumber},
};

/// What the forges reached through their REST APIs each read their own way,
/// for the activity and status they otherwise read alike.
pub(crate) trait RestReads: Backend {
    /// Each comment of the item's discussion by ID, with what changes when
    /// it is added or edited and its author. Every page: a comment missing
    /// from the set reads as deleted.
    async fn discussion(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        kind: ItemKind,
        number: u64,
    ) -> Result<Vec<(String, Entry)>>;

    /// Each review by ID with what changes when it is submitted, edited,
    /// dismissed or answered and its reviewer. By default inline comments
    /// are part of the discussion and verdicts have no ID, so each
    /// reviewer's verdicts are one entry.
    async fn review_activity(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Vec<(String, Entry)>> {
        let verdicts = self.verdicts(repo, account, number).await?;
        Ok(verdict_entries(verdicts.into_iter().map(
            |(reviewer, verdict)| (reviewer, format!("{verdict:?}")),
        )))
    }

    /// The CI checks on the PR's head commit.
    async fn checks(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        pull: &Current,
    ) -> Result<Vec<HeadCheck>>;

    /// Each submitted review's reviewer and verdict.
    async fn verdicts(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Vec<(String, Verdict)>>;
}

impl<T: RestReads> Activity for T {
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

    /// Mergeability and checks are read only while the PR is open.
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
            open_checks(self, repo, account, &pull),
        );
        let mut snapshot = Snapshot::item(&pull);
        snapshot.record_comments(DISCUSSION, discussion);
        snapshot.record_comments("reviews", reviews);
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
                open_checks(self, repo, account, &pull),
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

/// The item of each key with the greatest order, in key order; of those
/// with the same order, the first.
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

/// The checks on `pull`'s head while it is open; a closed PR has none to read.
async fn open_checks(
    reads: &impl RestReads,
    repo: &ForgeRepo,
    account: &Account,
    pull: &Current,
) -> Option<Result<Vec<HeadCheck>>> {
    if pull.item.state != ItemState::Open {
        return None;
    }
    Some(reads.checks(repo, account, pull).await)
}

/// The PR, suggesting logging in when the request fails.
pub(crate) async fn read_pull(
    repo: &ForgeRepo,
    account: &Account,
    number: PullNumber,
) -> Result<Current> {
    repo.read(account, ItemKind::Pr, number.get())
        .await
        .hint_login(&repo.kind())
}

/// Up to `search.limit` items of `kind` that a list endpoint under the
/// repository returns, keeping those in a state the search asks for.
pub(crate) async fn list_items(
    repo: &ForgeRepo,
    account: &Account,
    kind: ItemKind,
    endpoint: &str,
    search: &Search,
) -> Result<Vec<Item>> {
    listed(repo, account, endpoint, search.limit, |value| {
        let item = repo.current(kind, listed_number(repo, value)?, value)?.item;
        Ok(search.includes(item.state).then_some(item))
    })
    .await
}

/// How many listed PRs are read at once.
const PULL_READS: usize = 8;

/// The PRs `numbers` names, each read in full, in that order.
pub(crate) async fn read_pulls(
    repo: &ForgeRepo,
    account: &Account,
    numbers: Vec<u64>,
) -> Result<Vec<Item>> {
    futures_util::stream::iter(numbers)
        .map(|number| async move {
            Ok::<_, anyhow::Error>(repo.read(account, ItemKind::Pr, number).await?.item)
        })
        .buffered(PULL_READS)
        .try_collect()
        .await
}

/// The numbers of up to `limit` items a list endpoint under the repository
/// returns.
pub(crate) async fn listed_numbers(
    repo: &ForgeRepo,
    account: &Account,
    endpoint: &str,
    limit: usize,
) -> Result<Vec<u64>> {
    listed(repo, account, endpoint, limit, |value| {
        listed_number(repo, value).map(Some)
    })
    .await
}

/// Up to `limit` entries of a list endpoint under the repository as `read`
/// reads them, skipping those it reads as none, page by page until enough.
async fn listed<T>(
    repo: &ForgeRepo,
    account: &Account,
    endpoint: &str,
    limit: usize,
    mut read: impl FnMut(&Value) -> Result<Option<T>>,
) -> Result<Vec<T>> {
    let mut entries = Vec::new();
    repo.pages_while(account, &repo.repo_endpoint(endpoint), |batch| {
        for value in batch {
            entries.extend(read(value)?);
        }
        Ok(entries.len() < limit)
    })
    .await
    .hint_login(&repo.kind())?;
    entries.truncate(limit);
    Ok(entries)
}

fn listed_number(repo: &ForgeRepo, value: &Value) -> Result<u64> {
    value[repo.kind().number_field()]
        .as_u64()
        .filter(|number| *number > 0)
        .context("listed item has no number")
}

/// Each item's ID with the fields of it that matter for activity and its
/// author, which `author` reads from the item.
pub(crate) fn fingerprints(
    items: &[Value],
    fields: &[&str],
    author: fn(&Value) -> String,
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
                Entry::new(fingerprint, author(item)),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests;
