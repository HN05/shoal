use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
    time::Duration,
};

use shoal_forge::{
    activity::changes::{ChangeRequests, Changes},
    transport::account::Account,
    updates::Snapshot,
};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        link::LinkKind,
        reference::{ItemNumber, ItemRef},
    },
    numbers::PullNumber,
    updates::SnapshotState,
};
use shoal_protocol::time::UnixTime;
use shoal_refs::CommitId;
use tokio::sync::OnceCell;

const CLOCK_SKEW: Duration = Duration::from_secs(120);

#[derive(Default)]
pub(crate) struct History(Mutex<Previous>);

#[derive(Default)]
pub(in crate::wait) struct Previous {
    activity: LocalActivity,
    started: UnixTime,
    repositories: HashMap<String, Repository>,
}

#[derive(Default)]
struct LocalActivity {
    watches: HashMap<ItemRef, Snapshot>,
    changed_pulls: HashSet<ItemRef>,
    changed_commits: HashSet<(String, CommitId)>,
}

#[derive(Default)]
struct Repository {
    items: HashMap<ItemRef, Snapshot>,
    changes: Option<Changes>,
    current: OnceCell<Option<Changes>>,
}

impl History {
    pub(in crate::wait) fn take(&self) -> Previous {
        std::mem::take(&mut *self.lock())
    }

    pub(super) fn save(&self, mut previous: Previous) {
        let mut during = self.lock();
        previous.activity = std::mem::take(&mut during.activity);
        *during = previous;
    }

    pub(in crate::wait) fn watched(&self, item: &ItemRef, read: &Snapshot) {
        if item.kind() != LinkKind::Ci && !read.unread() {
            self.lock()
                .activity
                .watches
                .insert(item.clone(), read.clone());
        }
    }

    pub(crate) fn changed_checks(&self, pull: ItemRef) {
        self.lock().activity.changed_pulls.insert(pull);
    }

    pub(crate) fn changed_commit(&self, repo: &ForgeRepo, head: &CommitId) {
        self.lock()
            .activity
            .changed_commits
            .insert((repo.repository_url(), head.clone()));
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Previous> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Previous {
    pub(super) fn advance(
        mut self,
        started: UnixTime,
        reads: impl Iterator<Item = (ItemRef, Snapshot)>,
    ) -> Self {
        let mut repositories = HashMap::<String, Repository>::new();
        for (item, snapshot) in reads {
            if item.kind() == LinkKind::Ci
                || snapshot.unread()
                || snapshot.errors().next().is_some()
            {
                continue;
            }
            let url = item.repository().repository_url();
            repositories
                .entry(url)
                .or_default()
                .items
                .insert(item, snapshot);
        }
        for (url, repo) in &mut repositories {
            repo.changes = self
                .repositories
                .remove(url)
                .and_then(|last| last.current.into_inner().flatten());
        }
        Self {
            started,
            repositories,
            ..Self::default()
        }
    }

    pub(in crate::wait) async fn reuse(
        &self,
        forge: &ForgeRepo,
        account: &Account,
        item: &ItemRef,
    ) -> Option<Reuse> {
        let repo = self.repositories.get(&item.repository().repository_url())?;
        let snapshot = repo.items.get(item)?;
        if self
            .activity
            .watches
            .get(item)
            .is_some_and(|watch| watch != snapshot)
        {
            return None;
        }
        let since = self.started - CLOCK_SKEW;
        let current = repo.list_changes(forge, account, since).await?;
        let next = current.unchanged(item.number(), repo.changes.as_ref(), snapshot)?;
        let changed = self.activity.changed_pulls.contains(item)
            || next.head().is_some_and(|head| {
                self.activity
                    .changed_commits
                    .contains(&(forge.repository_url(), head.clone()))
                    || current.runs_changed(head, repo.changes.as_ref())
            });
        Some(reuse(item.number(), next, changed))
    }
}

impl Repository {
    async fn list_changes(
        &self,
        forge: &ForgeRepo,
        account: &Account,
        since: UnixTime,
    ) -> Option<&Changes> {
        self.current
            .get_or_init(|| async {
                let items = self
                    .items
                    .iter()
                    .map(|(item, read)| (item.number(), read.state()));
                forge
                    .changes_since(account, since, self.changes.as_ref(), items)
                    .await
                    .ok()
            })
            .await
            .as_ref()
    }
}

pub(in crate::wait) enum Reuse {
    Whole(Snapshot),
    RefreshChecks(PullNumber, Snapshot),
}

fn reuse(number: ItemNumber, snapshot: Snapshot, checks_changed: bool) -> Reuse {
    if let ItemNumber::Pr(number) = number
        && matches!(
            snapshot.state(),
            Some(SnapshotState::Open | SnapshotState::Merged)
        )
        && (checks_changed || snapshot.checks_pending())
    {
        return Reuse::RefreshChecks(number, snapshot);
    }
    Reuse::Whole(snapshot)
}
