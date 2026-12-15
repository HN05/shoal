//! What a watch or a hook delivers to a space's agent, and waiting for it.
use anyhow::{Result, ensure};
use shoal_forge_types::{
    items::link::{LinkKind, Selection},
    updates::Update,
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::Alert,
    byte_counts::ByteCount,
    links::Updates,
    model::{Space, SpaceRef},
    space_names::SpaceSelector,
};

use super::{
    UpdatesExt,
    followed::followed_items,
    framing::{Batch, Cut, RESPONSE_LIMIT, frame_cut, own_batch, with_unread_messages},
    poll::{POLL_INTERVAL, until, wait_for_updates, watch_deadline},
    wake_log::WakeWaitLog,
};
use crate::{Links, daemon::Daemon};
use shoal_daemon_base::claims::{ClaimKind, Wanted};

impl Links {
    /// The next messages or activity of the items `selection` names of the
    /// space `selector` names, an item of the registered `repository` for
    /// a chat without a repository, within `seconds`, or without a limit.
    pub async fn wait_items(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        selection: &Selection,
        repository: Option<&RepositoryId>,
        seconds: Option<u64>,
    ) -> Result<Updates> {
        if let Some(seconds) = seconds {
            ensure!(
                (1..=3600).contains(&seconds),
                "watch timeout must be between 1 and 3600 seconds"
            );
        }
        ensure!(
            selection.input.is_none() || selection.kind.is_some(),
            "explicit items need a kind"
        );
        let space = daemon.spaces().space(selector).await?;
        let repository = (self.watched_repository(daemon, &space, selection, repository)).await?;
        let watch = Watch {
            selection,
            repository: repository.as_ref(),
            deadline: watch_deadline(seconds),
            wakes: false,
        };
        self.wait_activity(daemon, &space, watch).await
    }

    /// The next messages or activity of the items `watch` selects of
    /// `space`, as [`Self::wait_items`] finds them, waiting first while a
    /// wake's are held back.
    async fn wait_activity(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        watch: Watch<'_>,
    ) -> Result<Updates> {
        let wait = self.waits().start(&space.id);
        loop {
            let updates = self.next_activity(daemon, space, watch, &wait).await?;
            if updates.superseded || !daemon.agents().manual_sleep(&space.id) {
                return Ok(updates);
            }
            if !watch.wakes || !wait.is_current() {
                return Ok(Updates::superseded());
            }
        }
    }

    async fn next_activity(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        watch: Watch<'_>,
        wait: &super::ActiveWait<'_>,
    ) -> Result<Updates> {
        let Watch {
            selection,
            repository,
            deadline,
            wakes,
        } = watch;
        // Subscribe before reading, so a message queued in between still wakes.
        let mut queued = self.signals.watch_messages();
        let mut background = self.signals.watch_item_updates();
        if wakes {
            tokio::select! {
                held = held_wakes(daemon, &space.id, &mut queued) => held?,
                () = wait.superseded.notified() => return Ok(Updates::superseded()),
            }
        }
        let unread = daemon.messages().unread_messages(&space.id).await?;
        let mut messages = unread.alerts;
        if !unread.wakes {
            // A cancelled poll leaves its deliveries pending for the newer wait.
            tokio::select! {
                updates = wait_for_updates(deadline, &mut background, || {
                    self.poll_space_activity(daemon, space, selection, repository)
                }) => {
                    let updates = updates?;
                    // Including settled ones queued while the wait ran. A
                    // newer delivery may take them and the updates meanwhile.
                    let unread = daemon.messages().deliverable_messages(space).await?;
                    if !wait.is_current() {
                        return Ok(Updates::superseded());
                    }
                    return with_unread_messages(updates, unread);
                }
                next = next_agent_messages(daemon, &space.id, &mut queued) => messages = next?,
                () = wait.superseded.notified() => return Ok(Updates::superseded()),
            }
        }
        // Messages still settling at the deadline wait for a later delivery.
        let messages = tokio::select! {
            settled = daemon.messages().settled_messages(space, messages) => settled?,
            () = wait.superseded.notified() => return Ok(Updates::superseded()),
            () = until(deadline) => return Ok(Updates::timed_out()),
        };
        // A newer wait or hook delivery reads the same unacknowledged messages.
        if !wait.is_current() {
            return Ok(Updates::superseded());
        }
        let mut batch = Updates::messages(messages);
        if wakes {
            let reserved = serde_json::to_vec(&batch.alerts)?.len();
            let children = self.delegated_spaces(daemon, &space.id).await?;
            batch.updates = self
                .unclaimed_agent_updates(space, &children, reserved)
                .await?
                .unwrap_or_default();
            if !wait.is_current() {
                return Ok(Updates::superseded());
            }
        }
        Ok(batch)
    }

    /// The wake hook's wait: the next messages or item activity of the agent
    /// of the space `selector` names, as an unfiltered [`Self::wait_items`]
    /// without a deadline finds them, unless a newer wait or delivery takes
    /// them first. It waits while a failed turn's retry holds wakes back, and
    /// the daemon logs how it ends without updates.
    pub async fn wait_space_updates(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Updates> {
        let space = daemon.spaces().space(selector).await?;
        let log = WakeWaitLog::start(&space.name);
        let watch = Watch {
            selection: &Selection::default(),
            repository: None,
            deadline: None,
            wakes: true,
        };
        let updates = self.wait_activity(daemon, &space, watch).await;
        log.answered(&updates);
        updates
    }

    /// What the agent of the space `selector` names has not received: its
    /// settled messages, its leftovers and the updates queued on its
    /// cursor, without waiting or polling the forge. Delivery replaces a
    /// running watch, which would otherwise deliver the same updates again.
    /// While cleanup or an item change holds the space's item claim, which can
    /// outlast a hook's wait, the updates wait for a later delivery.
    pub async fn agent_updates(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Updates> {
        let space = daemon.spaces().space(selector).await?;
        let id = space.id.clone();
        if daemon.agents().manual_sleep(&id) {
            return Ok(Updates::superseded());
        }
        let delivery = self.waits().start(&id);
        let messages = daemon.messages().deliverable_messages(&space).await?;
        // The messages, then the leftovers, share the response with the
        // updates.
        let messages_size = serde_json::to_vec(&messages)?.len();
        let leftovers = daemon
            .leftovers()
            .undelivered_leftovers(&id, RESPONSE_LIMIT.saturating_sub(messages_size))?;
        let reserved = messages_size + serde_json::to_vec(&leftovers)?.len();
        let children = self.delegated_spaces(daemon, &id).await?;
        let updates = self
            .unclaimed_agent_updates(&space, &children, reserved)
            .await?
            .unwrap_or_default();
        if !delivery.is_current() || daemon.agents().manual_sleep(&id) {
            return Ok(Updates::superseded());
        }
        Ok(Updates {
            alerts: messages,
            updates,
            leftovers,
            own_memory_rise: daemon.usage().rise_after_call(&id).map(ByteCount),
            timed_out: false,
            superseded: false,
        })
    }

    /// The updates a hook could deliver, or `None` while a claim prevents the read.
    pub async fn deliverable_updates(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
    ) -> Result<Option<Vec<Update>>> {
        let children = self.delegated_spaces(daemon, &space.id).await?;
        self.unclaimed_agent_updates(space, &children, 0).await
    }

    /// [`Self::gated_agent_updates`], or none while a claim holds the items
    /// of the space or its `children`. It reads without claiming them, so a
    /// hook's delivery and a check for one, which only read, write nothing,
    /// and so wake nothing that waits for the store to change. A claim
    /// that comes and goes between its two checks goes unseen: what it
    /// changed lands in transactions of its own, each of which a read sees
    /// whole or not at all. Splitting a delivery too large for one response
    /// writes the split, so that alone claims the items and reads again.
    async fn unclaimed_agent_updates(
        &self,
        space: &Space,
        children: &[SpaceRef],
        reserved: usize,
    ) -> Result<Option<Vec<Update>>> {
        let receives = Wanted::exclusive(ClaimKind::SpaceItems, receiving(&space.id, children));
        if self.claims.conflicts(&receives).await? {
            return Ok(None);
        }
        let batch = self.queued_batch(space, children, None).await?;
        let limit = RESPONSE_LIMIT.saturating_sub(reserved);
        let Cut::Between(fitting) = frame_cut(&batch, limit) else {
            let Some(_claim) = self.claims.try_take(receives).await? else {
                return Ok(None);
            };
            return (self.gated_agent_updates(space, children, None, reserved))
                .await
                .map(Some);
        };
        if self.claims.conflicts(&receives).await? {
            return Ok(None);
        }
        Ok(Some(
            (batch.into_iter().take(fitting))
                .map(|(_, update)| update)
                .collect(),
        ))
    }

    /// Whether updates are queued for the agent of `space`, read without
    /// the item claims.
    pub async fn updates_recorded(&self, daemon: &dyn Daemon, space: &Space) -> Result<bool> {
        let children = self.delegated_spaces(daemon, &space.id).await?;
        Ok(!self.queued_updates(space, None).await?.is_empty()
            || !self.delegated_pending(&children, None).await?.is_empty())
    }

    /// The updates queued for the agent of `space` that fit one response
    /// beside `reserved` bytes of its other content: those on its own
    /// cursor for its items of `kind`, or every kind and its branch, then
    /// those of the spaces below it it works on. The caller holds the item
    /// claims of the space and its `children`, or reads them unclaimed on
    /// either side.
    async fn gated_agent_updates(
        &self,
        space: &Space,
        children: &[SpaceRef],
        kind: Option<LinkKind>,
        reserved: usize,
    ) -> Result<Vec<Update>> {
        let batch = self.queued_batch(space, children, kind).await?;
        self.fit_response(batch, reserved).await
    }

    /// The updates of `kind`, or every kind, queued for the agent of
    /// `space`: those on its own cursor, then those of `children`.
    async fn queued_batch(
        &self,
        space: &Space,
        children: &[SpaceRef],
        kind: Option<LinkKind>,
    ) -> Result<Batch> {
        let mut batch = own_batch(&space.id, self.queued_updates(space, kind).await?);
        batch.extend(self.delegated_pending(children, kind).await?);
        Ok(batch)
    }

    /// The updates of `kind`, or every kind, queued for the agent of
    /// `space` that fit one response, once nothing holds the item claims of
    /// the space and the spaces below it whose activity it receives. Most
    /// polls find none queued, and a read that finds none claims nothing:
    /// what queues an update later wakes the waits again.
    pub(super) async fn queued_activity(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        kind: Option<LinkKind>,
    ) -> Result<Vec<Update>> {
        let children = self.delegated_spaces(daemon, &space.id).await?;
        if self.queued_batch(space, &children, kind).await?.is_empty() {
            return Ok(Vec::new());
        }
        let _gate = self
            .claims
            .space_items(receiving(&space.id, &children))
            .await?;
        self.gated_agent_updates(space, &children, kind, 0).await
    }

    /// The updates queued on the cursors of `children`, spaces below whose
    /// activity an agent receives, for their items of `kind`, or every kind
    /// and their branches, each naming its space.
    pub async fn delegated_pending(
        &self,
        children: &[SpaceRef],
        kind: Option<LinkKind>,
    ) -> Result<Batch> {
        let mut updates = Vec::new();
        for child in children {
            let keys = (followed_items(&self.store.state(), &child.id, kind)?.into_iter())
                .map(|url| url.to_string())
                .chain(
                    (child.branch())
                        .filter(|_| kind.is_none())
                        .map(ToString::to_string),
                )
                .collect::<Vec<_>>();
            let pending = self.pending_activity(&child.id, &keys).await?;
            updates.extend(pending.into_iter().map(|mut update| {
                update.workspace = Some(child.name.to_string());
                (child.id.clone(), update)
            }));
        }
        Ok(updates)
    }

    /// The updates queued on the cursor of `space` for a watch of `kind`:
    /// those of its items of that kind, or of every kind and its branch,
    /// when it has one.
    pub async fn queued_updates(
        &self,
        space: &Space,
        kind: Option<LinkKind>,
    ) -> Result<Vec<Update>> {
        let items = followed_items(&self.store.state(), &space.id, kind)?;
        let branch = (space.worktree())
            .filter(|_| kind.is_none())
            .and_then(|workspace| workspace.branch().cloned());
        let keys = items
            .into_iter()
            .map(|url| url.to_string())
            .chain(branch.map(String::from))
            .collect::<Vec<_>>();
        self.pending_activity(&space.id, &keys).await
    }

    /// The spaces below `id` whose activity its agent receives: children
    /// without an agent of their own, and theirs in turn.
    pub(super) async fn delegated_spaces(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Vec<SpaceRef>> {
        let (id, records) = (id.to_owned(), self.records.clone());
        let agents = daemon.agents().own_agents().await?;
        (self.store)
            .read(move |db| records.tree().delegated(db, &id, &agents))
            .await
    }
}

#[derive(Clone, Copy)]
struct Watch<'a> {
    selection: &'a Selection,
    repository: Option<&'a RepositoryId>,
    deadline: Option<tokio::time::Instant>,
    wakes: bool,
}

/// Return once the updates of the space `id` may wake its agent again,
/// looking again whenever a message is queued, as the retry's own message
/// and the user's are, and every [`POLL_INTERVAL`] for a retry dropped
/// without one.
async fn held_wakes(
    daemon: &dyn Daemon,
    id: &SpaceId,
    queued: &mut tokio::sync::watch::Receiver<u64>,
) -> Result<()> {
    while daemon.agents().wakes_held(id).await? {
        tokio::select! {
            changed = queued.changed() => changed?,
            () = tokio::time::sleep(POLL_INTERVAL) => {}
        }
    }
    Ok(())
}

/// The unread messages once one that wakes an idle agent is queued.
pub async fn next_agent_messages(
    daemon: &dyn Daemon,
    id: &SpaceId,
    queued: &mut tokio::sync::watch::Receiver<u64>,
) -> Result<Vec<Alert>> {
    loop {
        queued.changed().await?;
        let unread = daemon.messages().unread_messages(id).await?;
        if unread.wakes {
            return Ok(unread.alerts);
        }
    }
}

/// The IDs of space `id` and of `children`, whose activity its agent
/// receives: the item claims a delivery to that agent holds.
pub(super) fn receiving<'a>(
    id: &'a SpaceId,
    children: &'a [SpaceRef],
) -> impl Iterator<Item = &'a SpaceId> {
    children.iter().map(|child| &child.id).chain([id])
}

#[cfg(test)]
mod tests;
