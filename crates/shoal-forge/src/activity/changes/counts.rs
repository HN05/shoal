use std::collections::HashMap;

use anyhow::{Context, Result};
use shoal_forge_types::{ForgeRepo, items::reference::ItemNumber, numbers::IssueNumber};

use super::{ChangeFeeds, Changes, item_number};
use crate::{
    transport::{account::Account, api::TransportRequests, backend::Backend},
    updates::Snapshot,
};

#[derive(Default)]
pub(super) struct Counts {
    issues: HashMap<IssueNumber, u64>,
    next_page: Option<usize>,
}

impl Counts {
    pub(super) fn differs(&self, item: ItemNumber, snapshot: &Snapshot) -> bool {
        let ItemNumber::Issue(number) = item else {
            return false;
        };
        self.issues
            .get(&number)
            .is_some_and(|count| *count != snapshot.comments.len() as u64)
    }
}

pub(super) async fn issue_counts(
    repo: &ForgeRepo,
    account: &Account,
    oldest: Option<IssueNumber>,
    previous: Option<&Changes>,
) -> Result<Counts> {
    let page = previous.and_then(|last| last.counts.next_page).unwrap_or(1);
    let (Some(oldest), Some(path)) = (oldest, repo.kind().issue_counts_path(page)) else {
        return Ok(Counts::default());
    };
    let rows = repo.whole_list(account, &repo.repo_endpoint(&path)).await?;
    let mut counts = Counts::default();
    for row in &rows {
        let number = IssueNumber::new(item_number(repo, row)?);
        let count = row["comments"]
            .as_u64()
            .context("issue has no comment count")?;
        counts.issues.insert(number, count);
    }
    if rows.len() == repo.kind().page_size().1
        && counts.issues.keys().all(|n| n.get() > oldest.get())
    {
        counts.next_page = Some(page + 1);
    }
    Ok(counts)
}
