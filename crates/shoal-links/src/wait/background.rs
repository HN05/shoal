//! The background poll of spaces' linked items, which queues what changed
//! on each space's watch cursor.
pub(crate) mod history;
pub(super) mod pass;
mod seen;
mod sweep;

pub use sweep::SpacePoll;

use shoal_store::{Read, Write, spaces};
use std::collections::HashMap;

use anyhow::{Context, Result};
use shoal_daemon_base::events;
use shoal_forge::updates::{ReviewSync, Snapshot};
use shoal_forge_types::items::{link::Selection, reference::ItemRef};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{model::Relation, space_names::SpaceName, time::UnixTime};
use shoal_store::tree::OwnAgents;

use super::{
    activity::{Delivery, Polled},
    branch_report::BranchReport,
    followed::{followed_links, observed_item, opened_open_prs},
    merge_lookups::{MergeTarget, follow_merge},
    records::{ObservedWriter, StoredObserved},
    sharing::Record,
    starts::PollStart,
    synced::synced_activity,
};
use crate::{Links, daemon::Daemon, follow_ups::FollowUps};
use seen::{PolledSpace, Seen};

impl Links {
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
            // A background poll checks the branch only beside an assigned PR.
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
        let synced = synced_activity(daemon, id, &observations);
        let owned = id.to_owned();
        let follow_ups = self
            .store
            .write(move |tx| {
                let read = BaselineRead {
                    merges: merges.as_ref(),
                    agents: &agents,
                    synced,
                };
                record_baseline(tx, &owned, observations, &read)
            })
            .await?;
        (self.observed).note(id, Record::Baseline, observed.iter(), recorded_at);
        Ok(follow_ups)
    }
}

/// What a background poll of a space read outside its transaction.
struct BaselineRead<'a> {
    /// Where the merges the poll saw are followed, when they are.
    merges: Option<&'a MergeTarget>,
    agents: &'a OwnAgents,
    /// What the review sync delivers of each PR, by its URL.
    synced: HashMap<String, ReviewSync>,
}

/// Record `observations` on the background baseline of the space `id`, one
/// of each item it polls, journaling what changed of the items it follows
/// but what the review sync delivers, and following the merges they show.
/// What the space acts on of what changed follows the commit.
fn record_baseline(
    tx: &Write<'_>,
    id: &SpaceId,
    observations: Vec<(String, Snapshot)>,
    read: &BaselineRead<'_>,
) -> Result<FollowUps> {
    let items = baseline_items(&tx.state(), id)?;
    let mut seen = Seen::default();
    for (url, snapshot) in observations {
        let Some((relation, item)) = items.iter().find(|(_, item)| item.url() == url) else {
            continue;
        };
        let observed = Observed {
            item,
            relation: *relation,
            snapshot,
        };
        record_baseline_item(tx, id, observed, read, &mut seen)?;
    }
    Ok(seen.follow_ups(&polled_space(&tx.read(), id, read.agents)?))
}

fn baseline_items(state: &shoal_store::State, id: &SpaceId) -> Result<Vec<(Relation, ItemRef)>> {
    if spaces::workspace_row(state, id).is_some_and(|row| {
        row.state == shoal_protocol::state::WorkspaceState::Preparing
            && matches!(
                row.checkout,
                shoal_store::workspace_records::StoredCheckout::Pending { .. }
            )
    }) {
        return Ok(crate::linked::assigned_urls(state, id)?
            .into_iter()
            .map(|issue| (Relation::Assigned, issue))
            .collect());
    }
    shoal_store::require_ready_space(state, id)?;
    let mut polled = followed_links(state, id, None)?;
    let opened = opened_open_prs(state, id)?;
    polled.extend(opened.into_iter().map(|pr| (Relation::Opened, pr)));
    Ok(polled)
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

struct Observed<'a> {
    item: &'a ItemRef,
    relation: Relation,
    snapshot: Snapshot,
}

/// Record `observed` on the space `id`'s baseline, adding what changed
/// since the last read to `seen`. The first read establishes the baseline,
/// unless [`start_baseline`] did when the space's watch started.
fn record_baseline_item(
    tx: &Write<'_>,
    id: &SpaceId,
    observed: Observed<'_>,
    read: &BaselineRead<'_>,
    seen: &mut Seen,
) -> Result<()> {
    let Observed {
        item,
        relation,
        mut snapshot,
    } = observed;
    let url = item.url();
    let mut previous = observed_item(&tx.state(), id, url);
    if previous.is_none() && snapshot.unread() {
        return Ok(());
    }
    let now = UnixTime::now();
    snapshot.normalize(previous.as_ref().unwrap_or(&Snapshot::default()), now);
    if let (Some(previous), Some(synced)) = (previous.as_mut(), read.synced.get(url)) {
        previous.adopt_synced(&snapshot, synced);
    }
    if let Some(target) = read.merges {
        follow_merge(tx, id, url, &snapshot, target, now)?;
    }
    for update in seen.activity(relation, item, previous.as_ref(), &snapshot) {
        events::record_item_activity(tx, id, item.kind(), url, &update)?;
    }
    save_observation(tx, id, url, &snapshot)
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
