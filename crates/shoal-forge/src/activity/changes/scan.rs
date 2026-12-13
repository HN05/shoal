use std::collections::{HashMap, HashSet};

use anyhow::Result;
use futures_util::future::try_join_all;
use serde_json::Value;
use shoal_forge_types::{
    ForgeRepo,
    items::{link::ItemKind, reference::ItemNumber},
    updates::SnapshotState,
};

use super::{ChangeFeeds, Changes, Listed, item_number, shared_numbers};
use crate::{
    items::ItemShapes,
    transport::{account::Account, api::TransportRequests},
    updates::Snapshot,
};

#[derive(Default)]
pub(super) struct Followed {
    pub has_pulls: bool,
    lists: HashMap<&'static str, HashSet<ItemNumber>>,
}

impl Followed {
    pub(super) fn new(
        repo: &ForgeRepo,
        items: impl Iterator<Item = (ItemNumber, Option<SnapshotState>)>,
    ) -> Self {
        let mut followed = Self::default();
        for (item, state) in items {
            let kind = match item {
                ItemNumber::Issue(_) => ItemKind::Issue,
                ItemNumber::Pr(_) => {
                    followed.has_pulls = true;
                    if !matches!(state, Some(SnapshotState::Closed | SnapshotState::Merged)) {
                        continue;
                    }
                    ItemKind::Pr
                }
                ItemNumber::Run(_) => continue,
            };
            let path = repo.kind().scan_list(kind);
            followed.lists.entry(path).or_default().insert(item);
        }
        followed
    }

    pub(super) async fn scan(
        self,
        repo: &ForgeRepo,
        account: &Account,
        previous: Option<&Changes>,
    ) -> Result<HashMap<&'static str, Scan>> {
        let pages = self.lists.into_iter().map(|(path, items)| async move {
            let last = previous.and_then(|changes| changes.scans.get(path));
            let scan = read_page(repo, account, path, items, last).await?;
            Ok::<_, anyhow::Error>((path, scan))
        });
        Ok(try_join_all(pages).await?.into_iter().collect())
    }
}

#[derive(Default)]
pub(super) struct Scan {
    listed: HashMap<ItemNumber, Listed>,
    unseen: HashSet<ItemNumber>,
    next_page: Option<usize>,
}

impl Scan {
    pub(super) fn differs(&self, item: ItemNumber, snapshot: &Snapshot) -> bool {
        let missing = self.next_page.is_none() && self.unseen.contains(&item);
        missing
            || self
                .listed
                .get(&item)
                .is_some_and(|listed| listed.differs(snapshot))
    }

    fn record(&mut self, repo: &ForgeRepo, rows: &[Value], page: usize, more: bool) -> Result<()> {
        for row in rows {
            for item in shared_numbers(item_number(repo, row)?) {
                if self.unseen.remove(&item) {
                    self.listed.insert(item, listed_item(repo, item, row)?);
                }
            }
        }
        if more && !self.unseen.is_empty() {
            self.next_page = Some(page + 1);
        }
        Ok(())
    }
}

fn listed_item(repo: &ForgeRepo, item: ItemNumber, row: &Value) -> Result<Listed> {
    // A combined issue list represents even a PR without its branches.
    let kind = match item {
        ItemNumber::Pr(_) if !repo.kind().numbers_items_together() => ItemKind::Pr,
        _ => ItemKind::Issue,
    };
    let current = repo.kind().listed_item(repo, kind, item.get(), row)?;
    Ok(Listed::of(&current))
}

async fn read_page(
    repo: &ForgeRepo,
    account: &Account,
    path: &str,
    mut items: HashSet<ItemNumber>,
    previous: Option<&Scan>,
) -> Result<Scan> {
    let mut page = 1;
    if let Some(last) = previous
        && let Some(next) = last.next_page
    {
        items.retain(|number| last.unseen.contains(number));
        page = next;
    }
    let endpoint = repo.repo_endpoint(path);
    let (rows, more) = repo.read_page(account, &endpoint, page).await?;
    let mut scan = Scan {
        unseen: items,
        ..Default::default()
    };
    scan.record(repo, &rows, page, more)?;
    Ok(scan)
}

#[cfg(test)]
mod tests;
