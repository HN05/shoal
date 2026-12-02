//! The background poll of spaces' linked items, which queues what changed
//! on each space's watch cursor.
use shoal_store::records::Json;
use shoal_store::{Write, spaces};
use std::sync::Arc;

use anyhow::Result;
use futures_util::{StreamExt, stream};
use rusqlite::{Connection, params};
use shoal_daemon_base::events;
use shoal_forge::updates::Snapshot;
use shoal_forge_types::{
    items::{
        link::{LinkKind, Selection},
        reference::ItemRef,
    },
    updates::{SnapshotState, UpdateKind},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{model::Space, state::WorkspaceState, time::UnixTime};

use super::{
    activity::{Delivery, Polled},
    branch_report::{BranchReport, branch_report},
    conflict_cancels::Conflict,
    followed::{followed_items, observed_item, opened_open_prs},
    merge_lookups::{MergeTarget, follow_merge, followed_pr},
    reads::Lookup,
    starts::PollStart,
};
use crate::{
    Links,
    daemon::Daemon,
    follow_ups::{FollowUp, FollowUps},
    space::LinkSpace,
};

/// How many spaces the background poll reads at once: a slow forge must not
/// hold back every other space's poll.
const POLLED_SPACES_AT_ONCE: usize = 4;

impl Links {
    /// Poll the linked items of every polled space and queue the changes on
    /// each space's cursor.
    pub async fn poll_linked_item_activity(self: &Arc<Self>, daemon: &dyn Daemon) -> Result<()> {
        let mut polls = stream::iter(self.polled_spaces(daemon).await?)
            .map(|space| async move {
                let result = self.poll_space_item_activity(daemon, &space).await;
                (space, result)
            })
            .buffer_unordered(POLLED_SPACES_AT_ONCE);
        let mut failure = None;
        while let Some((space, result)) = polls.next().await {
            let Err(error) = result else {
                continue;
            };
            // The limit is the forge's, not the space's; a later poll retries.
            if self.notify_rate_limit(&error).await {
                continue;
            }
            failure.get_or_insert_with(|| {
                error.context(format!("background item activity for {}", space.name))
            });
        }
        failure.map_or(Ok(()), Err)
    }

    /// The spaces whose linked items the background poll reads: every
    /// ready space of a repository, whether or not its agent runs. A space
    /// without a repository records no links to read.
    pub async fn polled_spaces(&self, daemon: &dyn Daemon) -> Result<Vec<LinkSpace>> {
        let spaces = daemon.spaces().present_spaces().await?.into_iter();
        (spaces.filter(|space| space.repository_id.is_some() && is_ready(space)))
            .map(LinkSpace::own)
            .collect()
    }

    /// Link the runs of the space's merges, then read the activity of its
    /// polled items, and record and queue what changed. A failed lookup of
    /// either holds back neither.
    pub async fn poll_space_item_activity(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: &LinkSpace,
    ) -> Result<()> {
        let followed = self.follow_merge_runs(daemon, space).await;
        let polled = self.poll_space_items(daemon, space).await;
        polled.and(followed)
    }

    /// Read the activity of the space's polled items, and of the opened PRs
    /// whose merges it follows, and record and queue what changed.
    async fn poll_space_items(&self, daemon: &dyn Daemon, space: &LinkSpace) -> Result<()> {
        let id = space.id.to_owned();
        let items = self
            .store
            .read(move |db| followed_items(db, &id, None))
            .await?;
        let opened = self.opened_prs_to_follow(daemon, &space.id).await?;
        if items.is_empty() && opened.is_empty() {
            return Ok(());
        }
        let start = self.poll_start();
        let report = branch_report(&items);
        let mut items = self.items_to_look_up(space, items).await?;
        items.extend(opened.into_iter().map(Lookup::from));
        let activity = (self.item_activity(items, &Selection::default())).await;
        let mut observations = Vec::new();
        observations.extend(
            self.background_branch_observation(daemon, space, report)
                .await,
        );
        // A failed item lookup must not hold back the branch's changes.
        let looked_up = match activity {
            Ok(activity) => {
                let recorded = self.record_background_activity(daemon, &space.id, activity.clone());
                self.follow_up(daemon, recorded.await?).await;
                observations.splice(0..0, activity);
                Ok(())
            }
            Err(error) => Err(error),
        };
        self.queue_background_updates(daemon, &space.id, observations, start)
            .await?;
        looked_up
    }

    /// The background poll's check of `space`'s branch, made only beside a
    /// linked PR: without one, a watch checks the branch.
    async fn background_branch_observation(
        &self,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        report: BranchReport,
    ) -> Option<(String, Snapshot)> {
        let branch = space
            .branch()
            .filter(|_| report == BranchReport::ChangedOnBothSides)?;
        self.branch_observation(daemon, space, branch.to_owned(), report)
            .await
    }

    /// Queue `observations` on the workspace's cursor, so its agent receives
    /// them without a running watch.
    /// The cursor drops those of items the space's watch does not follow,
    /// such as the opened PRs read only for their merges.
    pub async fn queue_background_updates(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        observations: Vec<(String, Snapshot)>,
        start: PollStart,
    ) -> Result<()> {
        let polled = Polled {
            selection: &Selection::default(),
            // A background poll checks the branch only beside a linked PR.
            report: BranchReport::ChangedOnBothSides,
            start,
            delivery: Delivery::Queued,
        };
        (self.record_poll(daemon, id, observations, polled).await).map(drop)
    }

    /// Record what changed since the last poll.
    pub async fn record_background_activity(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        observations: Vec<(String, Snapshot)>,
    ) -> Result<FollowUps> {
        // The baseline sees a merge whatever the cursor still delivers.
        let merges = self.merge_target(daemon, id, &observations).await?;
        let id = id.to_owned();
        self.store
            .write(move |tx| record_baseline(tx, &id, observations, merges.as_ref()))
            .await
    }
}

/// Record `observations` on the background baseline of the space `id`, one
/// of each item it polls, journaling what changed of the items it follows,
/// and following the merges they show into `merges`' branch. What the
/// space acts on of what changed follows the commit.
fn record_baseline(
    tx: &Write<'_>,
    id: &SpaceId,
    observations: Vec<(String, Snapshot)>,
    merges: Option<&MergeTarget>,
) -> Result<FollowUps> {
    shoal_store::require_ready_space(tx, id)?;
    let linked = followed_items(tx, id, None)?;
    let opened = opened_open_prs(tx, id)?;
    let mut seen = Seen::default();
    for (url, snapshot) in observations {
        let Some((kind, followed)) = polled_kind(&linked, &opened, &url) else {
            continue;
        };
        let observed = Observed {
            url: &url,
            kind,
            followed,
            snapshot,
        };
        record_baseline_item(tx, id, observed, merges, &mut seen)?;
    }
    seen.follow_ups(tx, id)
}

/// The kind of the polled item at `url`, among the `linked` items the space
/// follows and the `opened` PRs read only for their merges, and whether the
/// space follows it.
fn polled_kind(linked: &[ItemRef], opened: &[ItemRef], url: &str) -> Option<(LinkKind, bool)> {
    let find = |items: &[ItemRef]| {
        items
            .iter()
            .find(|item| item.url() == url)
            .map(ItemRef::kind)
    };
    (find(linked).map(|kind| (kind, true))).or_else(|| find(opened).map(|kind| (kind, false)))
}

struct Observed<'a> {
    url: &'a str,
    kind: LinkKind,
    /// Whether the space follows the item's activity, which the space's log
    /// records, rather than only its merge.
    followed: bool,
    snapshot: Snapshot,
}

/// Record `observed` on the space `id`'s baseline, adding what changed
/// since the last read to `seen`. The first read establishes the baseline.
fn record_baseline_item(
    tx: &Write<'_>,
    id: &SpaceId,
    observed: Observed<'_>,
    merges: Option<&MergeTarget>,
    seen: &mut Seen,
) -> Result<()> {
    let (url, mut snapshot) = (observed.url, observed.snapshot);
    let previous = observed_item(tx, id, url)?;
    if previous.is_none() && snapshot.unread() {
        return Ok(());
    }
    let now = UnixTime::now();
    snapshot.normalize(previous.as_ref().unwrap_or(&Snapshot::default()), now);
    // A first read that shows the merge follows it, as a watch's first does.
    let merged = |read: &Snapshot| read.state() == Some(SnapshotState::Merged);
    if let Some(target) =
        merges.filter(|_| merged(&snapshot) && !previous.as_ref().is_some_and(merged))
    {
        follow_merge(tx, id, url, &snapshot, target, now)?;
    }
    if let Some(previous) = previous {
        seen.changed_draft |= previous.draft_changed(&snapshot);
        seen.lost_assignee |= previous.assignee_removed(&snapshot);
        for update in previous.changes(&snapshot, url) {
            seen.merged |= update.kind == UpdateKind::Merged;
            if update.kind == UpdateKind::MergeConflict {
                seen.conflicts
                    .extend(owned_conflict(tx, id, url, &snapshot)?);
            }
            if observed.followed {
                events::record_item_activity(tx, id, observed.kind, url, &update)?;
            }
        }
    }
    save_observation(tx, id, url, &snapshot)
}

/// The conflict of the PR at `url` at the head `snapshot` shows, when the
/// space `id` is assigned the PR or opened it, and so owns it.
fn owned_conflict(
    db: &rusqlite::Connection,
    id: &SpaceId,
    url: &str,
    snapshot: &Snapshot,
) -> Result<Option<Conflict>> {
    let Some(head) = snapshot
        .head()
        .filter(|head| snapshot.conflict_reported_at(head))
    else {
        return Ok(None);
    };
    let pr = followed_pr(db, id, url)?;
    Ok(pr.map(|pr| Conflict {
        pr,
        head: head.clone(),
    }))
}

/// Whether `space` is ready for work: a worktree once its setup readied it;
/// a space without one has no setup to wait for.
fn is_ready(space: &Space) -> bool {
    (space.worktree()).is_none_or(|worktree| worktree.state == WorkspaceState::Ready)
}

/// What a background poll saw change that Shoal acts on.
#[derive(Default)]
struct Seen {
    merged: bool,
    /// A PR moved into or out of draft.
    changed_draft: bool,
    lost_assignee: bool,
    /// The PR heads the space owns that the poll newly saw conflict with
    /// their base.
    conflicts: Vec<Conflict>,
}

impl Seen {
    /// What the space `id` does about what the poll saw: sync its
    /// repository once one of its items merged, publish its progress once
    /// a PR moved into or out of draft, settle the agent account on its
    /// issues again once one lost an assignee, since another Shoal acting
    /// as the same account may have taken it off one an agent here works,
    /// and cancel the CI of the PR heads of its branch that newly conflict.
    fn follow_ups(self, db: &Connection, id: &SpaceId) -> Result<FollowUps> {
        let mut follow_ups = FollowUps::default();
        let repository = (spaces::facts(db, id)?).and_then(|facts| facts.repository);
        if let Some(repository) = repository.filter(|_| self.merged) {
            follow_ups = follow_ups.then(FollowUp::SyncRepository(repository));
        }
        if self.changed_draft {
            follow_ups = follow_ups.then(FollowUp::PublishProgress(id.clone()));
        }
        if self.lost_assignee {
            follow_ups = follow_ups.then(FollowUp::SettleAgents(id.clone()));
        }
        let workspace = spaces::find_workspace(db, id)?;
        if !self.conflicts.is_empty() && workspace.is_some_and(|w| w.branch().is_some()) {
            let cancel = FollowUp::CancelConflictingRuns(id.clone(), self.conflicts);
            follow_ups = follow_ups.then(cancel);
        }
        Ok(follow_ups)
    }
}

/// Store `snapshot` as the background poll's observation of the item at
/// `url` for the space `id`, taking the title it shows as the item's.
pub fn save_observation(
    db: &Write<'_>,
    id: &SpaceId,
    url: &str,
    snapshot: &Snapshot,
) -> Result<()> {
    db.execute(
        "INSERT INTO space_item_activity(space_id,url,state,record) VALUES (?1,?2,?3,?4)
         ON CONFLICT(space_id,url) DO UPDATE SET state=excluded.state,record=excluded.record",
        params![
            id,
            url,
            snapshot.state(),
            Json::<super::records::ObservedItem>::new(snapshot.clone())
        ],
    )?;
    if let Some(title) = snapshot.title() {
        crate::linked::refresh_titles(db, id, url, title)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
