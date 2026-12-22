use anyhow::{Context, Result};
use shoal_daemon_base::callers::Caller;
use shoal_forge::{
    conventions::labels::history::LabelHistoryRequests as _,
    items::{action::ActionRequests as _, item::ItemRequests as _},
    transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        action::{Action, same_label},
        item::{Current, Item},
        link::ItemKind,
        reference::ItemRef,
    },
    numbers::PullNumber,
};
use shoal_protocol::links::pull_merge::{PullMerge, QueueChange};
use shoal_refs::CommitId;

use super::decide::{
    QueueLabel, ensure_head, ensure_queue_runs, ensure_queueable, label_change, label_edits,
    queue_change,
};
use crate::{
    Links,
    actions::Target,
    daemon::Daemon,
    merge_queue::{committed::QueueSettings, queued::queued_pr},
    place::Place,
    target::ForgeTarget,
};

impl Links {
    pub(super) async fn change_queue(
        &self,
        daemon: &dyn Daemon,
        target: &ForgeTarget,
        pull: &ItemRef,
        action: &Action,
        queue: &QueueSettings,
        caller: &Caller,
    ) -> Result<PullMerge> {
        let change = queue_change(action, queue)?;
        ensure_queue_runs(change, target.forge()?.kind())?;
        let _claims = self.claim_item_action(target, pull, false).await?;
        let current = self.read_pull(target, pull).await?;
        let approved = action
            .merge_head()
            .filter(|_| change == QueueChange::Queued);
        if change == QueueChange::Queued {
            ensure_queueable(pull, &current.item, &queue.default_branch)?;
        }
        if let Some(approved) = approved {
            ensure_head(pull, current.head_sha.as_ref(), approved)?;
        }
        let label = self.queue_label(target, &current, &queue.label, change);
        let label = label.await?;
        let Some((first, last)) = label_edits(change, label, &queue.label) else {
            return Ok(PullMerge {
                item: current.item,
                queue: Some(change),
            });
        };
        if let Some(first) = first {
            self.apply_as_user(daemon, target, pull, &first, caller)
                .await?;
        }
        let item = self
            .apply_as_user(daemon, target, pull, &last, caller)
            .await?;
        if let Some(approved) = approved {
            let kept =
                self.keep_approved_head(daemon, target, pull, approved, &queue.label, caller);
            kept.await?;
        }
        Ok(PullMerge {
            item,
            queue: Some(change),
        })
    }

    /// The head an approval to queue `pull` binds, read only once the PR is
    /// one the queue takes, so nobody is asked to approve one it refuses.
    pub(crate) async fn queueable_head(
        &self,
        target: &ForgeTarget,
        pull: &ItemRef,
        queue: &QueueSettings,
    ) -> Result<CommitId> {
        ensure_queue_runs(QueueChange::Queued, target.forge()?.kind())?;
        let current = self.read_pull(target, pull).await?;
        ensure_queueable(pull, &current.item, &queue.default_branch)?;
        current.head_sha.context("the forge names no PR head")
    }

    async fn read_pull(&self, target: &ForgeTarget, pull: &ItemRef) -> Result<Current> {
        let user = self.forges.user_account();
        let number = pull.number().get();
        (target.forge()?.read(&user, ItemKind::Pr, number).await)
            .with_context(|| format!("could not read {pull}"))
    }

    /// Where the PR's label stands for `change`. Leaving the queue takes off
    /// any label the PR carries, so only joining it reads whom it counts for.
    async fn queue_label(
        &self,
        target: &ForgeTarget,
        current: &Current,
        label: &str,
        change: QueueChange,
    ) -> Result<QueueLabel> {
        let carried = (current.item.labels.iter()).any(|carried| same_label(carried, label, true));
        let queued = change == QueueChange::Queued;
        let Some(head) = current.head_sha.as_ref().filter(|_| carried && queued) else {
            return Ok(match carried {
                true => QueueLabel::Stale,
                false => QueueLabel::Absent,
            });
        };
        let forge = target.forge()?;
        let user = self.forges.user_account();
        let number = current.item.number;
        let holds = holds_label(forge, &user, label, number, head).await?;
        Ok(match holds {
            true => QueueLabel::Holding,
            false => QueueLabel::Stale,
        })
    }

    /// A push while the label went on leaves a label on a head nobody
    /// approved, so the label comes off again.
    async fn keep_approved_head(
        &self,
        daemon: &dyn Daemon,
        target: &ForgeTarget,
        pull: &ItemRef,
        approved: &CommitId,
        label: &str,
        caller: &Caller,
    ) -> Result<()> {
        let current = self.read_pull(target, pull).await?;
        let Err(moved) = ensure_head(pull, current.head_sha.as_ref(), approved) else {
            return Ok(());
        };
        let removal = label_change(QueueChange::Unqueued, label);
        self.apply_as_user(daemon, target, pull, &removal, caller)
            .await
            .context("could not take the merge queue's label off again")?;
        Err(moved.context("the merge queue's label came off again"))
    }

    /// The queue counts only the user's label, so the label goes on with the
    /// user's login whoever asked.
    async fn apply_as_user(
        &self,
        daemon: &dyn Daemon,
        target: &ForgeTarget,
        pull: &ItemRef,
        action: &Action,
        caller: &Caller,
    ) -> Result<Item> {
        let forge = target.forge()?;
        let user = self.forges.user_account();
        let number = pull.number().get();
        let Some(Place::Space(space)) = target.own_place() else {
            let applied = forge.apply(&user, ItemKind::Pr, number, action).await;
            let applied = applied.with_context(|| format!("could not {} {pull}", action.verb()));
            return Ok(applied?.item);
        };
        let own = Target {
            kind: ItemKind::Pr,
            number,
            url: pull.to_string(),
        };
        (self.apply_own(daemon, &space.id, forge, &user, own, action, caller)).await
    }
}

/// Whether the queue counts the label the PR carries: the user's login added
/// it last, at `head`.
async fn holds_label(
    forge: &ForgeRepo,
    user: &Account,
    label: &str,
    number: u64,
    head: &CommitId,
) -> Result<bool> {
    if queued_pr(forge, user, label, number).await?.is_none() {
        return Ok(false);
    }
    let covered = forge.labelled_head(user, PullNumber::new(number), label, head);
    Ok(covered.await?.as_ref() == Some(head))
}

#[cfg(test)]
mod tests;
