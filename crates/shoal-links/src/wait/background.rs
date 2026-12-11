//! The background poll of spaces' linked items, which queues what changed
//! on each space's watch cursor.
mod seen;

use shoal_store::{Read, Write, spaces};
use std::{collections::HashMap, sync::Arc};

use anyhow::{Context, Result};
use futures_util::{StreamExt, stream};
use shoal_daemon_base::events;
use shoal_forge::updates::Snapshot;
use shoal_forge_types::{
    items::{link::Selection, reference::ItemRef},
    updates::{SnapshotState, UpdateKind},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::polls::Follow, model::Space, space_names::SpaceName, state::WorkspaceState, time::UnixTime,
};
use shoal_store::tree::OwnAgents;

use super::{
    activity::{Delivery, Polled},
    branch_report::{BranchReport, branch_report},
    conflict_cancels::Conflict,
    followed::{Follower, followed_items, observed_item, opened_open_prs},
    merge_lookups::{MergeTarget, follow_merge, followed_pr},
    pr_ends::PrEnd,
    reads::Lookup,
    records::{ObservedWriter, StoredObserved},
    sharing::{self, Record},
    starts::PollStart,
};
use crate::{
    Links, daemon::Daemon, follow_ups::FollowUps, head_statuses::PolledHead, space::LinkSpace,
};
use seen::{PolledSpace, Seen};

/// How many spaces the background poll reads at once: a slow forge must not
/// hold back every other space's poll.
const POLLED_SPACES_AT_ONCE: usize = 4;

impl Links {
    /// Poll the linked items of every polled space and queue the changes on
    /// each space's cursor. Announce what this machine follows and polls to
    /// the hub's other machines, and read the items it polls for them.
    pub async fn poll_linked_item_activity(self: &Arc<Self>, daemon: &dyn Daemon) -> Result<()> {
        let now = UnixTime::now();
        let hosts = self.announce_polled_hosts(now);
        let listed = self.watch_starts().mark();
        let present = daemon.spaces().present_spaces().await?;
        // A space busy for a while, such as one updating, keeps its guard.
        self.observed.keep_spaces(&present);
        self.watch_starts().keep_spaces(&present, listed);
        let mut polls = stream::iter(polled(present)?)
            .map(|space| async move {
                let polled = self.poll_space_item_activity(daemon, &space).await;
                (space, polled)
            })
            .buffer_unordered(POLLED_SPACES_AT_ONCE);
        let mut failure = None;
        let mut follows = Vec::new();
        while let Some((space, polled)) = polls.next().await {
            follows.extend(polled.follows);
            let Err(error) = polled.outcome else {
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
        self.announce_follows(follows);
        self.poll_for_others(&hosts, UnixTime::now()).await;
        failure.map_or(Ok(()), Err)
    }

    /// The spaces whose linked items the background poll reads: every
    /// ready space of a repository, whether or not its agent runs. A space
    /// without a repository records no links to read.
    pub async fn polled_spaces(&self, daemon: &dyn Daemon) -> Result<Vec<LinkSpace>> {
        polled(daemon.spaces().present_spaces().await?)
    }

    /// Link the runs of the space's merges, then read the activity of its
    /// polled items, and record and queue what changed. A failed lookup of
    /// either holds back neither.
    pub async fn poll_space_item_activity(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: &LinkSpace,
    ) -> SpacePoll {
        let followed = self.follow_merge_runs(daemon, space).await;
        let mut polled = self.poll_space_items(daemon, space).await;
        polled.outcome = polled.outcome.and(followed);
        polled
    }

    /// Read the activity of the space's polled items, and of the opened PRs
    /// whose merges it follows, and record and queue what changed. Takes
    /// the reads other machines of the hub share where it is their turn to
    /// read.
    async fn poll_space_items(&self, daemon: &dyn Daemon, space: &LinkSpace) -> SpacePoll {
        let lookups = match self.space_lookups(space).await {
            Ok(lookups) => lookups,
            Err(error) => return SpacePoll::failed(error),
        };
        let follows = (lookups.items.iter())
            .map(|lookup| sharing::follow(&lookup.item))
            .collect();
        let outcome = self.poll_lookups(daemon, space, lookups).await;
        SpacePoll { follows, outcome }
    }

    /// The items the background poll looks up for `space`: those it follows
    /// whose activity is still to come, and the open PRs it opened, read
    /// for their merges, conflicts and review statuses.
    async fn space_lookups(&self, space: &LinkSpace) -> Result<SpaceLookups> {
        let state = self.store.state();
        let followed = followed_items(&state, &space.id, None)?;
        let opened = opened_open_prs(&state, &space.id)?;
        let any = !followed.is_empty() || !opened.is_empty();
        // The poll begins before it reads what the space knows of each item.
        let start = self.poll_start();
        let report = branch_report(&followed);
        let mut items = self.items_to_look_up(space, followed, Follower::Background);
        items.extend(opened.into_iter().map(Lookup::from));
        Ok(SpaceLookups {
            items,
            report,
            any,
            start,
        })
    }

    /// Read or take the activity of `lookups`, and record and queue what
    /// changed of them and of the space's branch.
    async fn poll_lookups(
        &self,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        lookups: SpaceLookups,
    ) -> Result<()> {
        if !lookups.any {
            return Ok(());
        }
        let turns = self.take_turns(&space.id, lookups.items, UnixTime::now());
        let activity = self.polled_item_activity(turns.read).await;
        let mut observations = Vec::new();
        observations.extend(
            self.background_branch_observation(daemon, space, lookups.report)
                .await,
        );
        // A failed item lookup must hold back neither the branch's changes
        // nor the reads other machines made.
        let (activity, looked_up) = match activity {
            Ok(activity) => (activity, Ok(())),
            Err(error) => (Vec::new(), Err(error)),
        };
        let baseline: Vec<_> = (activity.iter().cloned()).chain(turns.baseline).collect();
        if !baseline.is_empty() {
            let recorded = self.record_polled_baseline(daemon, &space.id, baseline, &turns.began);
            self.follow_up(daemon, recorded.await?).await;
        }
        observations.splice(0..0, activity.into_iter().chain(turns.cursor));
        let start = lookups.start;
        (self.queue_polled_updates(daemon, &space.id, observations, start, turns.began)).await?;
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
        (self.queue_polled_updates(daemon, id, observations, start, HashMap::new())).await
    }

    /// Queue `observations` as [`Self::queue_background_updates`] does,
    /// those of the items in `taken` from the other reads they were taken
    /// from, which began at the given times.
    async fn queue_polled_updates(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        observations: Vec<(String, Snapshot)>,
        start: PollStart,
        taken: HashMap<String, UnixTime>,
    ) -> Result<()> {
        let polled = Polled {
            selection: &Selection::default(),
            // A background poll checks the branch only beside a linked PR.
            report: BranchReport::ChangedOnBothSides,
            start,
            taken,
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
        (self.record_polled_baseline(daemon, id, observations, &HashMap::new())).await
    }

    /// Record `observations` on the baseline as
    /// [`Self::record_background_activity`] does, those of the items in
    /// `taken` from the other reads they were taken from, which began at the
    /// given times. A taken read the baseline recorded the item since is
    /// left out: it is checked under the space's claim, which a watch start
    /// establishing a baseline holds as well.
    async fn record_polled_baseline(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        mut observations: Vec<(String, Snapshot)>,
        taken: &HashMap<String, UnixTime>,
    ) -> Result<FollowUps> {
        let _claim = self.claims.space_items([id]).await?;
        let began = |url: &String| taken[url];
        let recorded = (self.observed).recorded_since(id, Record::Baseline, taken.keys(), began);
        observations.retain(|(url, _)| !recorded.contains(url));
        let recorded_at = UnixTime::now();
        let observed: Vec<String> = observations.iter().map(|(url, _)| url.clone()).collect();
        // The baseline sees a merge whatever the cursor still delivers.
        let merges = self.merge_target(daemon, id, &observations).await?;
        let agents = daemon.agents().own_agents().await?;
        let owned = id.to_owned();
        let follow_ups = self
            .store
            .write(move |tx| record_baseline(tx, &owned, observations, merges.as_ref(), &agents))
            .await?;
        (self.observed).note(id, Record::Baseline, observed.iter(), recorded_at);
        Ok(follow_ups)
    }
}

/// The spaces of `present` a background poll reads the links of: those
/// ready, in a repository.
fn polled(present: Vec<Space>) -> Result<Vec<LinkSpace>> {
    (present.into_iter())
        .filter(|space| space.repository_id().is_some() && is_ready(space))
        .map(LinkSpace::own)
        .collect()
}

/// What a background poll of one space found: the items it follows, which
/// the machine announces, and whether it polled them.
pub struct SpacePoll {
    pub follows: Vec<Follow>,
    pub outcome: Result<()>,
}

impl SpacePoll {
    fn failed(error: anyhow::Error) -> Self {
        Self {
            follows: Vec::new(),
            outcome: Err(error),
        }
    }
}

/// The items a background poll looks up for a space, and what its check of
/// the space's branch reports.
struct SpaceLookups {
    items: Vec<Lookup>,
    report: BranchReport,
    /// Whether the space follows any item, so its branch is checked.
    any: bool,
    start: PollStart,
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
    agents: &OwnAgents,
) -> Result<FollowUps> {
    shoal_store::require_ready_space(&tx.state(), id)?;
    let state = tx.state();
    let linked = followed_items(&state, id, None)?;
    let opened = opened_open_prs(&state, id)?;
    let mut seen = Seen::default();
    for (url, snapshot) in observations {
        let Some((item, followed)) = polled_item(&linked, &opened, &url) else {
            continue;
        };
        let observed = Observed {
            url: &url,
            item,
            followed,
            snapshot,
        };
        record_baseline_item(tx, id, observed, merges, &mut seen)?;
    }
    Ok(seen.follow_ups(&polled_space(&tx.read(), id, agents)?))
}

/// What the space `id` records of itself that its follow-ups depend on.
fn polled_space(db: &Read<'_>, id: &SpaceId, agents: &OwnAgents) -> Result<PolledSpace> {
    let facts = spaces::facts(db.state(), id).with_context(|| format!("no space {id}"))?;
    let workspace = spaces::find_workspace(db.state(), id)?;
    Ok(PolledSpace {
        id: id.clone(),
        name: SpaceName::from(facts.name),
        repository: facts.repository,
        branch: workspace.is_some_and(|workspace| workspace.branch().is_some()),
        own_agent: agents.has(id),
    })
}

/// The polled item at `url`, among the `linked` items the space follows
/// and the `opened` PRs read only for their merges, and whether the space
/// follows it.
fn polled_item<'a>(
    linked: &'a [ItemRef],
    opened: &'a [ItemRef],
    url: &str,
) -> Option<(&'a ItemRef, bool)> {
    let find = |items: &'a [ItemRef]| items.iter().find(|item| item.url() == url);
    (find(linked).map(|item| (item, true))).or_else(|| find(opened).map(|item| (item, false)))
}

struct Observed<'a> {
    url: &'a str,
    item: &'a ItemRef,
    /// Whether the space follows the item's activity, which the space's log
    /// records, rather than only its merge.
    followed: bool,
    snapshot: Snapshot,
}

/// Record `observed` on the space `id`'s baseline, adding what changed
/// since the last read to `seen`. The first read establishes the baseline,
/// unless [`start_baseline`] did when the space's watch started.
fn record_baseline_item(
    tx: &Write<'_>,
    id: &SpaceId,
    observed: Observed<'_>,
    merges: Option<&MergeTarget>,
    seen: &mut Seen,
) -> Result<()> {
    let (url, mut snapshot) = (observed.url, observed.snapshot);
    let previous = observed_item(&tx.state(), id, url);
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
                    .extend(owned_conflict(&tx.state(), id, url, &snapshot)?);
            }
            if observed.followed {
                let kind = observed.item.kind();
                events::record_item_activity(tx, id, kind, url, &update)?;
                let ended = PrEnd::of(kind, update.kind);
                seen.ended.extend(ended.map(|end| (url.to_owned(), end)));
            }
        }
    }
    seen.heads.extend(PolledHead::of(observed.item, &snapshot));
    save_observation(tx, id, url, &snapshot)
}

/// The conflict of the PR at `url` at the head `snapshot` shows, when the
/// space `id` is assigned the PR or opened it, and so owns it.
fn owned_conflict(
    state: &shoal_store::State,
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
    let pr = followed_pr(state, id, url)?;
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

/// Establish the background baseline of the item at `url` for the space
/// `id` from `snapshot`, which its watch read as it started, unless a poll
/// already did: an end between the link and the first background read is
/// then a change the baseline sees. An item that ended before is left to
/// the first background read, which follows its merge. Returns whether it
/// established the baseline.
pub fn start_baseline(
    db: &Write<'_>,
    id: &SpaceId,
    url: &str,
    snapshot: &Snapshot,
) -> Result<bool> {
    if snapshot.unread() || snapshot.concluded() || observed_item(&db.state(), id, url).is_some() {
        return Ok(false);
    }
    let mut snapshot = snapshot.clone();
    snapshot.normalize(&Snapshot::default(), UnixTime::now());
    save_observation(db, id, url, &snapshot)?;
    Ok(true)
}

/// Store `snapshot` as the background poll's observation of the item at
/// `url` for the space `id`, taking the title it shows as the item's.
pub fn save_observation(
    tx: &Write<'_>,
    id: &SpaceId,
    url: &str,
    snapshot: &Snapshot,
) -> Result<()> {
    let observed = StoredObserved {
        space_id: id.clone(),
        url: url.to_owned(),
        state: snapshot.state(),
        snapshot: snapshot.kept(),
    };
    tx.put(&ObservedWriter::new(), observed);
    if let Some(title) = snapshot.title() {
        crate::linked::refresh_titles(tx, id, url, title)?;
    }
    Ok(())
}

/// Forget the background poll's observation of the item at `url` for the
/// space `id`.
pub(crate) fn forget_observation(tx: &Write<'_>, id: &SpaceId, url: &str) {
    tx.remove(&ObservedWriter::new(), &super::records::key(id, url));
}

#[cfg(test)]
mod tests;
