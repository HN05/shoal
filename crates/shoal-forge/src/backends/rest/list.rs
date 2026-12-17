use anyhow::{Context, Result};
use futures_util::{StreamExt, TryStreamExt};
use serde_json::Value;

use crate::{
    items::{
        ItemShapes,
        item::{ItemRequests, ItemSteps},
    },
    transport::{account::Account, api::TransportRequests, backend::LoginHint},
};
use shoal_forge_types::{
    ForgeRepo,
    items::{item::Item, link::ItemKind, list::Search},
};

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

const PULL_READS: usize = 8;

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

/// The total the forge reports in `header` for every page of the list, if
/// it reports one.
pub(crate) async fn listed_total(
    repo: &ForgeRepo,
    account: &Account,
    endpoint: &str,
    header: &str,
) -> Result<Option<u64>> {
    let endpoint = repo.repo_endpoint(endpoint);
    let total = repo.read_header(account, &endpoint, header).await?;
    total
        .map(|total| {
            (total.trim().parse())
                .with_context(|| format!("{header} of {endpoint} is not a count: {total}"))
        })
        .transpose()
}

fn listed_number(repo: &ForgeRepo, value: &Value) -> Result<u64> {
    value[repo.kind().number_field()]
        .as_u64()
        .filter(|number| *number > 0)
        .context("listed item has no number")
}

#[cfg(test)]
mod tests;
