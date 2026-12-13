use std::{collections::HashMap, sync::Mutex, time::Duration};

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
use tokio::sync::OnceCell;

const CLOCK_SKEW: Duration = Duration::from_secs(120);

#[derive(Default)]
pub(crate) struct History(Mutex<Previous>);

#[derive(Default)]
pub(in crate::wait) struct Previous {
    started: UnixTime,
    repositories: HashMap<String, Repository>,
}

#[derive(Default)]
struct Repository {
    items: HashMap<ItemRef, Snapshot>,
    changes: Option<Changes>,
    current: OnceCell<Option<Changes>>,
}

impl History {
    pub(in crate::wait) fn take(&self) -> Previous {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub(super) fn save(&self, previous: Previous) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = previous;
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
        let since = self.started - CLOCK_SKEW;
        let current = repo.list_changes(forge, account, since).await?;
        let next = current.unchanged(item.number(), repo.changes.as_ref(), snapshot)?;
        Some(reuse(item.number(), next))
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
                let pulls = self.items.keys().any(|item| item.kind() == LinkKind::Pr);
                forge.changes_since(account, since, pulls).await.ok()
            })
            .await
            .as_ref()
    }
}

pub(in crate::wait) enum Reuse {
    Whole(Snapshot),
    RefreshChecks(PullNumber, Snapshot),
}

fn reuse(number: ItemNumber, snapshot: Snapshot) -> Reuse {
    if let ItemNumber::Pr(number) = number
        && snapshot.state() == Some(SnapshotState::Open)
        && snapshot.head_checks().any(|(_, state)| !state.complete())
    {
        return Reuse::RefreshChecks(number, snapshot);
    }
    Reuse::Whole(snapshot)
}
