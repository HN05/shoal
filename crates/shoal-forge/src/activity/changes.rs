mod scan;

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

use anyhow::{Context, Result};
use futures_util::future::try_join_all;
use serde_json::Value;
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    ci::{run_action::Run, run_view::RunFilter},
    items::{item::Current, link::ItemKind, reference::ItemNumber},
    numbers::{IssueNumber, PullNumber},
    updates::SnapshotState,
};
use shoal_refs::{BranchName, CommitId};
use shoal_time::UnixTime;

use crate::{
    ci::run_view::RunViewSteps,
    items::ItemShapes,
    transport::{
        account::Account,
        api::{TransportRequests, encode},
    },
    updates::{ItemDetails, MergeRevision, Snapshot},
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait ChangeFeeds {
    fn scan_list(&self, kind: ItemKind) -> &'static str;

    fn feeds(&self, since: &str, pulls: bool) -> Vec<Feed>;
}

pub(crate) struct Feed {
    pub path: String,
    pub source: Source,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Source {
    Issues,
    Pulls,
    Both,
    OpenPulls,
    Comments,
    Inline,
}

#[derive(Default)]
pub struct Changes {
    open: HashMap<PullNumber, OpenPull>,
    runs: Vec<Run>,
    scans: HashMap<&'static str, scan::Scan>,
    items: HashMap<ItemNumber, u64>,
    comments: HashMap<ItemNumber, HashMap<(Source, u64), u64>>,
}

struct OpenPull {
    head: Option<CommitId>,
    base: Option<CommitId>,
    listed: Listed,
    local_head_branch: Option<BranchName>,
    conflict: Option<bool>,
}

struct Listed {
    details: ItemDetails,
    comments: Option<u64>,
}

impl Listed {
    fn of(current: &Current) -> Self {
        Self {
            details: ItemDetails::of(current),
            comments: current.comments,
        }
    }

    fn differs(&self, snapshot: &Snapshot) -> bool {
        self.comments
            .is_some_and(|count| snapshot.comment_count() != count)
            || snapshot
                .details
                .as_ref()
                .is_none_or(|seen| !seen.matches_listing(&self.details))
    }
}

impl Changes {
    pub fn runs_changed(&self, head: &CommitId, previous: Option<&Self>) -> bool {
        self.runs.iter().any(|run| {
            let commit = run.pull_head.as_ref().or(run.commit.as_ref());
            commit == Some(head) && previous.is_none_or(|old| !old.runs.contains(run))
        })
    }

    pub fn unchanged(
        &self,
        number: ItemNumber,
        previous: Option<&Self>,
        snapshot: &Snapshot,
    ) -> Option<Snapshot> {
        if self.changed(number, previous)
            || self
                .scans
                .values()
                .any(|scan| scan.differs(number, snapshot))
        {
            return None;
        }
        let ItemNumber::Pr(number) = number else {
            return Some(snapshot.clone());
        };
        let Some(pull) = self.open.get(&number) else {
            return (snapshot.state() != Some(SnapshotState::Open)).then(|| snapshot.clone());
        };
        if snapshot.state() != Some(SnapshotState::Open)
            || pull.head != snapshot.head
            || pull.listed.differs(snapshot)
            || pull.local_head_branch != snapshot.local_head_branch
        {
            return None;
        }
        pull.refresh_conflict(snapshot)
    }

    fn record_open(&mut self, repo: &ForgeRepo, row: &Value) -> Result<()> {
        let number = item_number(repo, row)?;
        let pull = repo.kind().current(repo, ItemKind::Pr, number, row)?;
        let local_head_branch = pull.local_head_branch(repo);
        self.open.insert(
            PullNumber::new(number),
            OpenPull {
                listed: Listed::of(&pull),
                head: pull.head_sha,
                base: pull.base_sha,
                local_head_branch,
                conflict: pull.conflict,
            },
        );
        Ok(())
    }

    fn changed(&self, number: ItemNumber, previous: Option<&Self>) -> bool {
        let item = self.items.get(&number);
        if item.is_some() && item != previous.and_then(|list| list.items.get(&number)) {
            return true;
        }
        let seen = previous.and_then(|list| list.comments.get(&number));
        self.comments.get(&number).is_some_and(|comments| {
            comments
                .iter()
                .any(|(id, stamp)| seen.and_then(|old| old.get(id)) != Some(stamp))
        })
    }

    fn record(&mut self, repo: &ForgeRepo, source: Source, row: &Value) -> Result<()> {
        if source == Source::OpenPulls {
            return self.record_open(repo, row);
        }
        let updated = row["updated_at"]
            .as_str()
            .or_else(|| row["updated_on"].as_str())
            .context("change has no update time")?;
        UnixTime::from_rfc3339(updated).context("invalid update time")?;
        if matches!(source, Source::Comments | Source::Inline) {
            return self.record_comment(source, row, updated);
        }
        self.record_item(
            source,
            item_number(repo, row)?,
            item_fingerprint(row, updated),
        );
        Ok(())
    }

    fn record_comment(&mut self, source: Source, row: &Value, updated: &str) -> Result<()> {
        let number = comment_item(row)?;
        let id = row["id"].as_u64().context("comment has no ID")?;
        let stamp = fingerprint((updated, &row["body"]));
        for item in shared_numbers(number) {
            self.comments
                .entry(item)
                .or_default()
                .insert((source, id), stamp);
        }
        Ok(())
    }

    fn record_item(&mut self, source: Source, number: u64, stamp: u64) {
        let [issue, pull] = shared_numbers(number);
        if matches!(source, Source::Issues | Source::Both) {
            self.items.insert(issue, stamp);
        }
        if matches!(source, Source::Pulls | Source::Both) {
            self.items.insert(pull, stamp);
        }
    }
}

impl OpenPull {
    fn refresh_conflict(&self, snapshot: &Snapshot) -> Option<Snapshot> {
        if self.conflict.is_none() {
            return (self.base == snapshot.base && snapshot.conflict != Some(true))
                .then(|| snapshot.clone());
        }
        let mut next = snapshot.clone();
        next.base = self.base.clone();
        next.conflict = self.conflict;
        next.conflict_at = MergeRevision {
            head: self.head.clone(),
            base: self.base.clone(),
        };
        Some(next)
    }
}

// Two edits can share the same second on the forge.
fn item_fingerprint(row: &Value, updated: &str) -> u64 {
    let fields = [
        "state",
        "title",
        "body",
        "description",
        "content",
        "draft",
        "assignees",
        "assignee",
        "labels",
        "milestone",
        "comments",
        "user_notes_count",
    ];
    fingerprint((updated, fields.map(|field| &row[field])))
}

fn fingerprint(value: impl Hash) -> u64 {
    let mut hash = DefaultHasher::new();
    value.hash(&mut hash);
    hash.finish()
}

fn item_number(repo: &ForgeRepo, row: &Value) -> Result<u64> {
    row[repo.kind().number_field()]
        .as_u64()
        .filter(|n| *n > 0)
        .context("change has no item number")
}

fn shared_numbers(number: u64) -> [ItemNumber; 2] {
    [
        ItemNumber::Issue(IssueNumber::new(number)),
        ItemNumber::Pr(PullNumber::new(number)),
    ]
}

fn comment_item(row: &Value) -> Result<u64> {
    ["issue_url", "pull_request_url"]
        .into_iter()
        .filter_map(|key| row[key].as_str())
        .find_map(|url| url.trim_end_matches('/').rsplit('/').next()?.parse().ok())
        .filter(|number| *number > 0)
        .context("comment has no issue or PR number")
}

#[shoal_forge_derive::extension(pub ChangeRequests)]
impl ForgeRepo {
    pub async fn changes_since(
        &self,
        account: &Account,
        since: UnixTime,
        previous: Option<&Changes>,
        items: impl Iterator<Item = (ItemNumber, Option<SnapshotState>)>,
    ) -> Result<Changes> {
        let followed = scan::Followed::new(self, items);
        let since = since.utc_rfc3339().context("invalid start of poll")?;
        let feeds = self
            .kind()
            .feeds(&encode(&since, false), followed.has_pulls);
        let lists = feeds.into_iter().map(|feed| async move {
            let rows = self.pages(account, &self.repo_endpoint(&feed.path)).await?;
            Ok::<_, anyhow::Error>((feed.source, rows))
        });
        let (lists, runs, scans) = tokio::join!(
            try_join_all(lists),
            recent_runs(self, account, followed.has_pulls),
            followed.scan(self, account, previous)
        );
        let mut changes = Changes {
            runs,
            scans: scans?,
            ..Changes::default()
        };
        for (source, rows) in lists? {
            for row in rows {
                changes.record(self, source, &row)?;
            }
        }
        Ok(changes)
    }
}

async fn recent_runs(repo: &ForgeRepo, account: &Account, pulls: bool) -> Vec<Run> {
    if !pulls {
        return Vec::new();
    }
    let filter = RunFilter {
        branch: None,
        workflow: None,
        commit: None,
        limit: 50,
    };
    // Run lists can be private or disabled even where commit checks are public.
    repo.read_runs(account, &filter).await.unwrap_or_default()
}

#[cfg(test)]
mod tests;
