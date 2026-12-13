use std::collections::HashMap;

use anyhow::{Context, Result};
use futures_util::future::try_join_all;
use serde_json::Value;
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    items::reference::ItemNumber,
    numbers::{IssueNumber, PullNumber},
};
use shoal_time::UnixTime;

use crate::{
    items::ItemShapes,
    transport::{
        account::Account,
        api::{TransportRequests, encode},
    },
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait ChangeFeeds {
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
    Comments,
    Inline,
}

#[derive(Default)]
pub struct Changes {
    items: HashMap<ItemNumber, String>,
    comments: HashMap<ItemNumber, HashMap<(Source, u64), String>>,
}

impl Changes {
    pub fn changed(&self, number: ItemNumber, previous: Option<&Self>) -> bool {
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
        let updated = row["updated_at"]
            .as_str()
            .or_else(|| row["updated_on"].as_str())
            .context("change has no update time")?;
        UnixTime::from_rfc3339(updated).context("invalid update time")?;
        match source {
            Source::Comments | Source::Inline => self.record_comment(source, row, updated),
            Source::Issues | Source::Pulls | Source::Both => {
                let number = row[repo.kind().number_field()]
                    .as_u64()
                    .filter(|n| *n > 0)
                    .context("change has no item number")?;
                self.record_item(source, number, updated);
                Ok(())
            }
        }
    }

    fn record_comment(&mut self, source: Source, row: &Value, updated: &str) -> Result<()> {
        let number = comment_item(row)?;
        let id = row["id"].as_u64().context("comment has no ID")?;
        let stamp = format!("{updated}:{}", row["body"]);
        for item in shared_numbers(number) {
            self.comments
                .entry(item)
                .or_default()
                .insert((source, id), stamp.clone());
        }
        Ok(())
    }

    fn record_item(&mut self, source: Source, number: u64, updated: &str) {
        let [issue, pull] = shared_numbers(number);
        if matches!(source, Source::Issues | Source::Both) {
            self.items.insert(issue, updated.to_owned());
        }
        if matches!(source, Source::Pulls | Source::Both) {
            self.items.insert(pull, updated.to_owned());
        }
    }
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
        pulls: bool,
    ) -> Result<Changes> {
        let since = since.utc_rfc3339().context("invalid start of poll")?;
        let feeds = self.kind().feeds(&encode(&since, false), pulls);
        let lists = feeds.into_iter().map(|feed| async move {
            let rows = self.pages(account, &self.repo_endpoint(&feed.path)).await?;
            Ok::<_, anyhow::Error>((feed.source, rows))
        });
        let mut changes = Changes::default();
        for (source, rows) in try_join_all(lists).await? {
            for row in rows {
                changes.record(self, source, &row)?;
            }
        }
        Ok(changes)
    }
}

#[cfg(test)]
mod tests;
