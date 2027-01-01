use shoal_daemon_base::callers::Requester;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use anyhow::{Result, bail};
use futures_util::future::{FutureExt, select_all};
use shoal_agents::queue::store::PlannedItem;
use shoal_daemon_base::open_items::Following;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    forge::items::{link::ItemKind, reference::ItemRef},
    model::{QueueEntry, Relation, Space},
    open_items::OpenItems,
    subscriptions::records::{LinkingSpace, OpenItem, QueuedLaunch, Record, RepositoryItems},
};

use crate::daemon::{Manager, scope::Caller};

#[derive(Default)]
pub(super) struct OpenItemFollows(Vec<Follow>);

struct Follow {
    repository: RepositoryId,
    following: Result<Following, String>,
}

impl OpenItemFollows {
    /// Every caller reads any repository's forge, so a scoped caller may follow
    /// a repository beyond its scope.
    pub(super) async fn start(
        manager: &Arc<Manager>,
        repositories: &[RepositoryId],
    ) -> Result<Self> {
        if repositories.is_empty() {
            return Ok(Self::default());
        }
        let registered = (manager.coordination)
            .visible_repositories(&**manager, Caller::root())
            .await?;
        let mut follows = Vec::new();
        for id in repositories {
            let Some(repository) = registered.iter().find(|repository| repository.id == *id) else {
                bail!("no repository {id}");
            };
            let following = match &repository.origin {
                Some(origin) => Ok(manager.open_items.follow(origin, manager.clone())),
                None => Err("the repository has no origin remote".to_owned()),
            };
            follows.push(Follow {
                repository: id.clone(),
                following,
            });
        }
        Ok(Self(follows))
    }

    #[cfg(test)]
    pub(super) fn of(repository: RepositoryId, following: Following) -> Self {
        Self(vec![Follow {
            repository,
            following: Ok(following),
        }])
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) async fn changed(&mut self) -> Result<()> {
        let changes: Vec<_> = (self.0.iter_mut())
            .filter_map(|follow| follow.following.as_mut().ok())
            .map(|following| following.changed().boxed())
            .collect();
        if changes.is_empty() {
            return std::future::pending().await;
        }
        select_all(changes).await.0
    }

    fn current(&self) -> Vec<(RepositoryId, OpenItems)> {
        (self.0.iter())
            .map(|follow| {
                let items = match &follow.following {
                    Ok(following) => following.current(),
                    Err(error) => OpenItems::default().failed(error.clone()),
                };
                (follow.repository.clone(), items)
            })
            .collect()
    }

    pub(super) async fn records(
        &self,
        manager: &Manager,
        caller: &Caller,
        spaces: &[Space],
    ) -> Result<Vec<Record>> {
        let entries = manager.coordination.visible_queue(manager).await?;
        let state = ShoalState {
            spaces,
            queued: manager.agents.queued_items().await?,
            entries: &entries,
            blocking: manager.spaces.blocking_items().await?,
            every_space: caller.controls_every_space(),
        };
        Ok(records(&self.current(), &state))
    }
}

pub(super) struct ShoalState<'a> {
    pub spaces: &'a [Space],
    pub queued: Vec<(QueueEntryId, PlannedItem)>,
    pub entries: &'a [QueueEntry],
    pub blocking: HashMap<ItemRef, Vec<SpaceId>>,
    pub every_space: bool,
}

pub(super) fn records(followed: &[(RepositoryId, OpenItems)], state: &ShoalState) -> Vec<Record> {
    let linking = linking_spaces(state.spaces);
    let queued = queued_launches(state);
    let seen: HashSet<&SpaceId> = state.spaces.iter().map(|space| &space.id).collect();
    let mut records = Vec::new();
    for (repository, items) in followed {
        records.push(Record::OpenItems(RepositoryItems {
            repository_id: repository.clone(),
            read_at: items.read_at,
            error: items.error.clone(),
        }));
        records.extend(items.items.iter().map(|item| {
            let blocks = (state.blocking.get(&item.url).into_iter().flatten())
                .filter(|space| seen.contains(space))
                .cloned()
                .collect();
            let numbered =
                (item.kind == ItemKind::Pr).then(|| Named::Pr(repository.clone(), item.number));
            let queued = [Some(Named::Url(item.url.clone())), numbered]
                .into_iter()
                .flatten()
                .flat_map(|named| queued.get(&named).cloned().unwrap_or_default())
                .collect();
            Record::OpenItem(Box::new(OpenItem {
                repository_id: repository.clone(),
                item: item.clone(),
                spaces: linking.get(&item.url).cloned().unwrap_or_default(),
                queued,
                blocks,
            }))
        }));
    }
    records
}

fn linking_spaces(spaces: &[Space]) -> HashMap<ItemRef, Vec<LinkingSpace>> {
    let mut linking: HashMap<ItemRef, Vec<LinkingSpace>> = HashMap::new();
    for space in spaces {
        let links = &space.links;
        let assigned =
            (links.issues.iter().chain(&links.prs)).map(|item| (Relation::Assigned, item));
        let opened = links.opened.iter().map(|item| (Relation::Opened, item));
        let related = links.related.iter().map(|item| (Relation::Related, item));
        for (relation, item) in assigned.chain(opened).chain(related) {
            linking
                .entry(item.url.clone())
                .or_default()
                .push(LinkingSpace {
                    space_id: space.id.clone(),
                    relation,
                });
        }
    }
    linking
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Named {
    Url(ItemRef),
    Pr(RepositoryId, u64),
}

fn queued_launches(state: &ShoalState) -> HashMap<Named, Vec<QueuedLaunch>> {
    let seen: HashSet<&SpaceId> = state.spaces.iter().map(|space| &space.id).collect();
    let entries: HashMap<&QueueEntryId, &QueueEntry> = (state.entries.iter())
        .map(|entry| (&entry.id, entry))
        .collect();
    let mut queued: HashMap<Named, Vec<QueuedLaunch>> = HashMap::new();
    for (id, item) in &state.queued {
        let Some(entry) = entries.get(id) else {
            continue;
        };
        let reaches = [entry.space(), entry.queued_by.as_ref()]
            .into_iter()
            .flatten()
            .any(|space| seen.contains(space));
        let named = match item {
            PlannedItem::Url(url) => Named::Url(url.clone()),
            PlannedItem::PrNumber(number) => match &entry.repository_id {
                Some(repository) => Named::Pr(repository.clone(), *number),
                None => continue,
            },
        };
        if state.every_space || reaches {
            queued.entry(named).or_default().push(QueuedLaunch {
                entry: id.clone(),
                blockers: entry.blockers.clone(),
                held_by: entry.held_by().cloned(),
            });
        }
    }
    queued
}

#[cfg(test)]
mod tests;
