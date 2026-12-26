use anyhow::Result;
use futures_util::{StreamExt as _, stream};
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

/// The PRs that carry a queue's label, as far as their label histories read.
#[derive(Debug, Default)]
pub struct Labelled {
    pub queued: Vec<QueuedPr>,
    /// The labelled PRs whose history did not read, which may be queued or
    /// not.
    pub unread: Vec<UnreadLabel>,
}

#[derive(Debug)]
pub struct UnreadLabel {
    pub number: u64,
    pub error: anyhow::Error,
}

impl Labelled {
    /// The queued PRs, unless a labelled PR's history did not read.
    pub fn complete(self) -> Result<Vec<QueuedPr>> {
        match self.unread.into_iter().next() {
            Some(unread) => {
                let number = PullNumber::new(unread.number);
                Err(unread.error.context(format!("read {}", number.selector())))
            }
            None => Ok(self.queued),
        }
    }
}

/// The open PRs that carry `label` as `user`'s own login added it, in queue
/// order. A label another login added last does not queue its PR. One PR's
/// history that does not read leaves only that PR unread.
pub async fn queued_prs(forge: &ForgeRepo, user: &Account, label: &str) -> Result<Labelled> {
    let labelled = forge
        .list_numbers(user, ItemKind::Pr, &Search::labelled(label))
        .await?;
    if labelled.is_empty() {
        return Ok(Labelled::default());
    }
    let login = forge.account_login(user).await?;
    let reads: Vec<(u64, Result<Option<LabelAddition>>)> = stream::iter(labelled)
        .map(|number| async move {
            let pull = PullNumber::new(number);
            (number, forge.label_addition(user, pull, label).await)
        })
        .buffered(ADDITIONS_READ_AT_ONCE)
        .collect()
        .await;
    let (mut additions, mut unread) = (Vec::new(), Vec::new());
    for (number, read) in reads {
        match read {
            Ok(addition) => additions.push((number, addition)),
            Err(error) => unread.push(UnreadLabel { number, error }),
        }
    }
    Ok(Labelled {
        queued: in_queue_order(additions, &login),
        unread,
    })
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
