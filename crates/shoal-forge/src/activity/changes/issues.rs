use std::collections::{HashMap, HashSet};

use anyhow::Result;
use serde_json::Value;
use shoal_forge_types::{
    ForgeRepo,
    items::reference::ItemNumber,
    numbers::{IssueNumber, PullNumber},
};

use super::{ChangeFeeds, Changes, item_number};
use crate::{
    transport::{account::Account, api::TransportRequests},
    updates::Snapshot,
};

#[derive(Default)]
pub(super) struct Scan {
    comments: HashMap<ItemNumber, u64>,
    unseen: HashSet<ItemNumber>,
    next_page: Option<usize>,
}

impl Scan {
    pub(super) fn differs(&self, item: ItemNumber, snapshot: &Snapshot) -> bool {
        let missing = self.next_page.is_none() && self.unseen.contains(&item);
        missing
            || self
                .comments
                .get(&item)
                .is_some_and(|listed| *listed != snapshot.comment_count())
    }

    fn record(&mut self, repo: &ForgeRepo, rows: &[Value], page: usize, more: bool) -> Result<()> {
        for row in rows {
            let number = item_number(repo, row)?;
            let item = if row["pull_request"].is_null() {
                ItemNumber::Issue(IssueNumber::new(number))
            } else {
                ItemNumber::Pr(PullNumber::new(number))
            };
            if self.unseen.remove(&item)
                && let Some(count) = row["comments"].as_u64()
            {
                self.comments.insert(item, count);
            }
        }
        if more && !self.unseen.is_empty() {
            self.next_page = Some(page + 1);
        }
        Ok(())
    }
}

pub(super) async fn scan(
    repo: &ForgeRepo,
    account: &Account,
    mut issues: HashSet<ItemNumber>,
    previous: Option<&Changes>,
) -> Result<Scan> {
    if issues.is_empty() {
        return Ok(Scan::default());
    }
    let mut page = 1;
    if let Some(last) = previous.map(|last| &last.issues)
        && let Some(next) = last.next_page
    {
        issues.retain(|number| last.unseen.contains(number));
        page = next;
    }
    let endpoint = repo.repo_endpoint(repo.kind().issue_list());
    let (rows, more) = repo.read_page(account, &endpoint, page).await?;
    let mut scan = Scan {
        unseen: issues,
        ..Default::default()
    };
    scan.record(repo, &rows, page, more)?;
    Ok(scan)
}
