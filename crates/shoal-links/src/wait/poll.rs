//! A watch's polls of the items it follows, and what the background poll
//! shares with them.
use std::time::Duration;

use anyhow::{Context, Result};
use shoal_forge::{transport::limits::rate_limited, updates::Snapshot};
use shoal_forge_types::{
    items::{
        link::{LinkKind, Selection},
        reference::ItemRef,
    },
    updates::Update,
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    links::Updates,
    model::{ConflictCheck, Space, SpaceRef},
    space_names::SpaceSelector,
    time::UnixTime,
};

use super::{
    UpdatesExt,
    branch_report::{BranchReport, branch_conflicts, branch_report, watches_branch},
    delivery::receiving,
    followed::{Follower, merged_at, observed_item, recorded_activity},
    framing::{Batch, own_batch},
    reads::Lookup,
    starts::PollStart,
};
use crate::{Links, daemon::Daemon, space::LinkSpace};

/// How long a watch waits between polls of the forge.
pub const POLL_INTERVAL: Duration = Duration::from_secs(30);

impl Links {
    /// The activity of the items of `space` that `selection` names, as
    /// [`Self::poll_item_activity`] finds it, an item of the registered
    /// `repository` for a chat without a repository. A space without a
    /// repository has no items of its own to look up, and reads what is
    /// queued for it and the spaces below it of the selected kind.
    pub(super) async fn poll_space_activity(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        selection: &Selection,
        repository: Option<&RepositoryId>,
    ) -> Result<Vec<Update>> {
        match (space.repository_id(), &selection.input) {
            (None, None) => (self.queued_kind_activity(daemon, space, selection.kind)).await,
            _ => {
                self.poll_item_activity(daemon, &space.id, selection, repository)
                    .await
            }
        }
    }

    /// The activity of `kind`, or of every kind, queued for `space` and the
    /// spaces below it whose activity its agent receives, refusing a kind
    /// none of them links as a watch of a space's own items does.
    async fn queued_kind_activity(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        kind: Option<LinkKind>,
    ) -> Result<Vec<Update>> {
        self.ensure_links_kind(daemon, &space.id, kind).await?;
        self.queued_activity(daemon, space, kind).await
    }

    /// The activity of the items of the space `id` that `selection` names:
    /// the updates already queued for its agent, or else those a poll of
    /// the forge and of its branch finds now.
    pub async fn poll_item_activity(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        selection: &Selection,
        repository: Option<&RepositoryId>,
    ) -> Result<Vec<Update>> {
        // A selected item is the workspace's own.
        let children = match selection.input {
            Some(_) => Vec::new(),
            None => self.delegated_spaces(daemon, id).await?,
        };
        let space = (self.find_link_space(daemon, id, repository).await?)
            .with_context(|| format!("space {id} no longer exists"))?;
        let items = self.watched_items(daemon, &space, selection).await?;
        let report = branch_report(&items);
        let branch = watches_branch(selection).then(|| space.branch().map(str::to_owned));
        let branch = branch.flatten();
        let mut keys = items.iter().map(ToString::to_string).collect::<Vec<_>>();
        keys.extend(branch.clone());
        let pending = Pending {
            id,
            keys: &keys,
            children: &children,
            kind: selection.kind,
        };
        let mut pending = self.claimed_pending(pending).await?;
        if !pending.is_empty() {
            (self.summarize_failed_checks(daemon, &SpaceSelector::id(id), &mut pending)).await;
            return Ok(pending);
        }
        let start = self.poll_start();
        let items = self.items_to_look_up(&space, items, Follower::Watch);
        let items = self.item_activity(items, selection).await;
        let mut observations = Vec::new();
        if let Some(branch) = branch {
            observations.extend(
                self.branch_observation(daemon, &space, branch, report)
                    .await,
            );
        }
        match items {
            Ok(items) => {
                observations.splice(0..0, items);
                let mut updates = self
                    .deliver_observed(daemon, id, observations, selection, report, start)
                    .await?;
                (self.summarize_failed_checks(daemon, &SpaceSelector::id(id), &mut updates)).await;
                Ok(updates)
            }
            // A failed item lookup must not hold back the branch's conflicts.
            Err(error) => {
                let updates = self
                    .deliver_observed(daemon, id, observations, selection, report, start)
                    .await?;
                if updates.is_empty() {
                    self.notify_rate_limit(&error).await;
                    return Err(error);
                }
                Ok(updates)
            }
        }
    }

    /// The updates `pending` names that fit one response. Most polls find
    /// none, and a read that finds none claims nothing: what queues an
    /// update later wakes the waits again. Otherwise it reads them again
    /// under the item claims, since fitting a large batch writes its split.
    async fn claimed_pending(&self, pending: Pending<'_>) -> Result<Vec<Update>> {
        if self.pending_batch(&pending).await?.is_empty() {
            return Ok(Vec::new());
        }
        let receives = receiving(pending.id, pending.children);
        let _guard = self.claims.space_items(receives).await?;
        // A wait returns messages on their own, without updates.
        self.fit_response(self.pending_batch(&pending).await?, 0)
            .await
    }

    /// The updates `pending` names, on the space's own cursor, then on
    /// those of the spaces below it.
    async fn pending_batch(&self, pending: &Pending<'_>) -> Result<Batch> {
        let own = self.pending_activity(pending.id, pending.keys).await?;
        let mut batch = own_batch(pending.id, own);
        let delegated = self.delegated_pending(pending.children, pending.kind);
        batch.extend(delegated.await?);
        Ok(batch)
    }

    /// Record `observations` and return the updates that fit one response;
    /// the rest stay pending for the next.
    async fn deliver_observed(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        observations: Vec<(String, Snapshot)>,
        selection: &Selection,
        report: BranchReport,
        start: PollStart,
    ) -> Result<Vec<Update>> {
        let updates = self
            .record_observed(daemon, id, observations, selection, report, start)
            .await?;
        self.fit_response(own_batch(id, updates), 0).await
    }

    /// The local check of the workspace `space`'s `branch` as `report` keeps
    /// it, or none when it could report nothing: its assignment is done, so
    /// its work is finished and a failed check must not wake its agent, or a
    /// linked PR leaves conflicts to the forge and the repository lists no
    /// sensitive files. A check of a head an assigned PR merged at finds
    /// nothing.
    pub async fn branch_observation(
        &self,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        branch: String,
        report: BranchReport,
    ) -> Option<(String, Snapshot)> {
        if space.done() {
            return None;
        }
        let only_sensitive = report == BranchReport::ChangedOnBothSides;
        let check = daemon
            .conflicts()
            .watched_conflicts(&SpaceSelector::id(&space.id), only_sensitive)
            .await;
        let check = check.transpose()?;
        let check = check.and_then(|check| self.settled_by_merge(&space.id, check));
        Some((branch, branch_conflicts(check, report)))
    }

    /// `check`, settled where an assigned PR of the space `id` merged at its
    /// head: the default branch has that head's work, though under new
    /// commits where the merge rebased or squashed it.
    fn settled_by_merge(&self, id: &SpaceId, mut check: ConflictCheck) -> Result<ConflictCheck> {
        if merged_at(&self.store.state(), id, &check.head)? {
            check.settle();
        }
        Ok(check)
    }

    /// The `items` whose activity is still to come, as
    /// [`Snapshot::activity_ended`] decides, each with the activity the
    /// space's watch recorded of it: a merged PR has none, and once the
    /// space's assignment is done neither has an item seen closed nor a run
    /// seen finished, so a forge that cannot be reached fails no poll for
    /// them, as [`Follower::looks_up`] decides for `follower`.
    pub fn items_to_look_up(
        &self,
        space: &LinkSpace,
        items: Vec<ItemRef>,
        follower: Follower,
    ) -> Vec<Lookup> {
        let (state, done) = (self.store.state(), space.done());
        let mut open = Vec::new();
        for item in items {
            let known = recorded_activity(&state, &space.id, item.url());
            let baseline = observed_item(&state, &space.id, item.url());
            if follower.looks_up(known.as_ref(), baseline.as_ref(), done) {
                open.push(Lookup { item, known });
            }
        }
        open
    }
}

/// When a watch with a timeout of `seconds` started now ends.
pub fn watch_deadline(seconds: Option<u64>) -> Option<tokio::time::Instant> {
    seconds.map(|seconds| tokio::time::Instant::now() + Duration::from_secs(seconds))
}

/// Resolves at `deadline`, or never without one.
pub(super) async fn until(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// The updates queued for a watch's poll of the space `id`: those of `keys`
/// on its own cursor, and those of `kind` on the cursors of `children`,
/// the spaces below it whose activity it receives.
struct Pending<'a> {
    id: &'a SpaceId,
    keys: &'a [String],
    children: &'a [SpaceRef],
    kind: Option<LinkKind>,
}

/// Poll every [`POLL_INTERVAL`], or once a forge's rate limit ends, and at
/// once whenever `queued` changes, until `deadline`.
pub async fn wait_for_updates<F: std::future::Future<Output = Result<Vec<Update>>>>(
    deadline: Option<tokio::time::Instant>,
    queued: &mut tokio::sync::watch::Receiver<u64>,
    mut poll: impl FnMut() -> F,
) -> Result<Updates> {
    loop {
        // A cancelled poll may already have committed a pending delivery. The
        // next wait replays it, so the advertised timeout can remain strict.
        let polled = match deadline {
            Some(deadline) => match tokio::time::timeout_at(deadline, poll()).await {
                Ok(polled) => polled,
                Err(_) => return Ok(Updates::timed_out()),
            },
            None => poll().await,
        };
        let (updates, interval) = limited_poll(polled, UnixTime::now())?;
        if !updates.is_empty() {
            return Ok(Updates {
                updates,
                alerts: Vec::new(),
                leftovers: Vec::new(),
                own_memory_rise: None,
                timed_out: false,
                superseded: false,
            });
        }
        let sleep_for = if let Some(deadline) = deadline {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return Ok(Updates::timed_out());
            }
            interval.min(deadline - now)
        } else {
            interval
        };
        // A closed channel only disables the early wake.
        tokio::select! {
            () = tokio::time::sleep(sleep_for) => {}
            Ok(()) = queued.changed() => {}
        }
    }
}

/// The updates of a poll and how long to wait before the next one at `now`:
/// the poll interval, or until a forge that refused the
/// poll accepts requests.
fn limited_poll(polled: Result<Vec<Update>>, now: UnixTime) -> Result<(Vec<Update>, Duration)> {
    match polled {
        Ok(updates) => Ok((updates, POLL_INTERVAL)),
        Err(error) => {
            let Some(limit) = rate_limited(&error) else {
                return Err(error);
            };
            Ok((Vec::new(), POLL_INTERVAL.max(limit.wait_from(now))))
        }
    }
}

#[cfg(test)]
mod tests;
