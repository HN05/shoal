use anyhow::Result;
use futures_util::{StreamExt as _, TryStreamExt as _, stream};
use shoal_forge::{
    activity::view::ViewRequests as _, conventions::labels::history::LabelHistoryRequests as _,
    items::list::ListRequests as _, transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    conventions::labels::history::LabelAddition,
    items::{action::same_user, link::ItemKind, list::Search},
    numbers::PullNumber,
};
use shoal_protocol::time::UnixTime;

const ADDITIONS_READ_AT_ONCE: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedPr {
    pub number: u64,
    pub added_at: UnixTime,
}

/// The open PRs that carry `label` as `user`'s own login added it, in queue
/// order. A label another login added last does not queue its PR.
pub async fn queued_prs(forge: &ForgeRepo, user: &Account, label: &str) -> Result<Vec<QueuedPr>> {
    let labelled = forge
        .list(user, ItemKind::Pr, &Search::labelled(label))
        .await?;
    if labelled.is_empty() {
        return Ok(Vec::new());
    }
    let login = forge.account_login(user).await?;
    let additions: Vec<(u64, Option<LabelAddition>)> = stream::iter(labelled)
        .map(|item| async move {
            let number = PullNumber::new(item.number);
            let addition = forge.label_addition(user, number, label).await?;
            anyhow::Ok((item.number, addition))
        })
        .buffered(ADDITIONS_READ_AT_ONCE)
        .try_collect()
        .await?;
    Ok(in_queue_order(additions, &login))
}

/// The PR `number` as the queue holds it, unless `user`'s own login is not
/// the one that last added `label`.
pub async fn queued_pr(
    forge: &ForgeRepo,
    user: &Account,
    label: &str,
    number: u64,
) -> Result<Option<QueuedPr>> {
    let addition = forge.label_addition(user, PullNumber::new(number), label);
    let Some(addition) = addition.await? else {
        return Ok(None);
    };
    let login = forge.account_login(user).await?;
    Ok(same_user(&addition.login, &login).then_some(QueuedPr {
        number,
        added_at: addition.at,
    }))
}

/// Queued PRs go by the time the user's login added the label, then by
/// number.
fn in_queue_order(additions: Vec<(u64, Option<LabelAddition>)>, login: &str) -> Vec<QueuedPr> {
    let mut queued: Vec<QueuedPr> = (additions.into_iter())
        .filter_map(|(number, addition)| {
            let addition = addition.filter(|addition| same_user(&addition.login, login))?;
            Some(QueuedPr {
                number,
                added_at: addition.at,
            })
        })
        .collect();
    queued.sort_by_key(|pr| (pr.added_at, pr.number));
    queued
}

#[cfg(test)]
mod tests;
