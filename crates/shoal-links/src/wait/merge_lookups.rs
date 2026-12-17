use shoal_store::among::Among;
use shoal_store::kinds::{Index, Lifecycle, OnRemove, Reference};
use shoal_store::{Key, State, Write};
use std::collections::HashSet;
use std::time::Duration;

use anyhow::{Context, Result};
use shoal_daemon_base::events;
use shoal_forge::updates::{Snapshot, WatchRecord};
use shoal_forge_types::{
    ci::run_action::Run,
    items::{
        link::{ItemKind, LinkKind},
        reference::ItemRef,
    },
    updates::{SnapshotState, Update, UpdateKind},
};
use shoal_git::{self as git, default_branch::DefaultBranchLookup};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    events::MergeEvent, model::Relation, space_names::SpaceSelector, time::UnixTime,
};
use shoal_refs::{BranchName, CommitId};

use super::{cursor::cursor_record, followed::observed_item};
use crate::{Links, daemon::Daemon};

pub(super) mod owned;

shoal_store::stored_record! {
    pub(crate) LookupKind(StoredLookup) kind merge_runs {
        const REFERENCES: &'static [Reference<StoredLookup>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |lookup| Some(Key::new(lookup.space_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredLookup>] = &[BY_SPACE];
        const LIFECYCLE: Option<Lifecycle<StoredLookup>> = Some(Lifecycle {
            field: "state",
            state: |lookup| lookup.state.as_str(),
            moves: &[
                (LookupState::Looking.as_str(), LookupState::Following.as_str()),
                (LookupState::Looking.as_str(), LookupState::Ended.as_str()),
                (LookupState::Following.as_str(), LookupState::Ended.as_str()),
            ],
        });

        fn key(lookup: &StoredLookup) -> Key {
            lookup_key(&lookup.space_id, &lookup.merge_commit)
        }

        fn space(lookup: &StoredLookup) -> Option<SpaceId> {
            Some(lookup.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = LookupWriter;
    samples = tests::lookups();
}

const BY_SPACE: Index<StoredLookup> = Index {
    name: "by_space",
    key: |lookup| Some(Key::new(lookup.space_id.as_str())),
};

fn lookup_key(id: &SpaceId, commit: &CommitId) -> Key {
    Key::of(&[id.as_str(), commit.as_str()])
}

#[derive(Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub(crate) struct StoredLookup {
    space_id: SpaceId,
    merged: StoredMerged,
    merge_commit: CommitId,
    state: LookupState,
    branch: BranchName,
    merged_at: UnixTime,
    runs: Vec<ItemRef>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum StoredMerged {
    Pr(ItemRef),
    Push(String),
}

#[derive(
    Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
enum LookupState {
    Looking,
    Following,
    Ended,
}

impl LookupState {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Looking => "looking",
            Self::Following => "following",
            Self::Ended => "ended",
        }
    }
}

impl StoredLookup {
    fn of(id: &SpaceId, lookup: &MergeLookup) -> Self {
        let merged = match &lookup.merged {
            Merged::Pr(pr) => StoredMerged::Pr(pr.clone()),
            Merged::Push(remote) => StoredMerged::Push(remote.clone()),
        };
        Self {
            space_id: id.clone(),
            merged,
            merge_commit: lookup.commit.clone(),
            state: match lookup.looking {
                true => LookupState::Looking,
                false => LookupState::Following,
            },
            branch: lookup.branch.clone(),
            merged_at: lookup.merged_at,
            runs: lookup.runs.clone(),
        }
    }

    fn lookup(&self) -> MergeLookup {
        let merged = match &self.merged {
            StoredMerged::Pr(pr) => Merged::Pr(pr.clone()),
            StoredMerged::Push(remote) => Merged::Push(remote.clone()),
        };
        MergeLookup {
            merged,
            commit: self.merge_commit.clone(),
            branch: self.branch.clone(),
            merged_at: self.merged_at,
            looking: self.state == LookupState::Looking,
            runs: self.runs.clone(),
        }
    }
}

/// A run that has not started by then is not coming.
pub const LOOKUP_WINDOW: Duration = Duration::from_secs(10 * 60);

/// Long enough for a sync to fetch a listed run's commit so the run's
/// ancestry is known. A commit that never comes, such as one force-pushed
/// away, holds the space no longer.
pub const UNFETCHED_WAIT: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
pub struct Listed {
    pub runs: Vec<Run>,
    pub unfetched: bool,
}

pub const UNFOLLOWED_MERGE: &str = "Shoal cannot follow the default branch's CI runs \
    for this merge: the forge reported no merge commit";

#[derive(Clone)]
pub struct MergeTarget {
    pub default_branch: BranchName,
}

pub struct PushedMerge {
    pub space: SpaceId,
    pub remotes: Vec<String>,
    pub branch: BranchName,
    pub commit: CommitId,
}

pub enum Merged {
    Pr(ItemRef),
    Push(String),
}

impl Merged {
    pub(crate) fn pr(&self) -> Option<&str> {
        match self {
            Self::Pr(pr) => Some(pr.url()),
            Self::Push(_) => None,
        }
    }
}

pub struct MergeLookup {
    pub merged: Merged,
    pub commit: CommitId,
    pub branch: BranchName,
    pub merged_at: UnixTime,
    pub looking: bool,
    pub runs: Vec<ItemRef>,
}

impl Links {
    /// A failure to tell fails the recording of the observations, so the
    /// next read follows the merge it shows.
    pub async fn merge_target(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        observations: &[(String, Snapshot)],
    ) -> Result<Option<MergeTarget>> {
        if !has_owned_merge(&self.store.state(), id, observations)? {
            return Ok(None);
        }
        (self.configured_merge_target(daemon, id).await)
            .with_context(|| format!("could not tell whether {id} follows the runs of merges"))
    }

    pub async fn configured_merge_target(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<MergeTarget>> {
        let space = daemon.spaces().space(&SpaceSelector::id(id)).await?;
        let Some(repository) = space.repository_id().cloned() else {
            return Ok(None);
        };
        let settings = daemon.settings().space_settings(&space).await?;
        if !settings.pr.watch_merge_runs {
            return Ok(None);
        }
        let checkout = daemon.repositories().repository(&repository).await?;
        let default_branch =
            git::default_branch::resolve(&checkout.path, DefaultBranchLookup::Cached).await?;
        Ok(Some(MergeTarget { default_branch }))
    }
}

pub fn follow_reported_merge(
    tx: &Write<'_>,
    id: &SpaceId,
    url: &str,
    record: &mut WatchRecord,
    target: &MergeTarget,
    now: UnixTime,
) -> Result<()> {
    let merged = |update: &&mut Update| update.kind == UpdateKind::Merged;
    let Some(update) = record.pending.iter_mut().find(merged) else {
        return Ok(());
    };
    if follow_merge(tx, id, url, &record.snapshot, target, now)? == Following::NoMergeCommit {
        update.message = format!("{}\n{UNFOLLOWED_MERGE}", update.message);
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub enum Following {
    Not,
    Runs,
    NoMergeCommit,
}

pub fn follow_merge(
    db: &Write<'_>,
    id: &SpaceId,
    url: &str,
    snapshot: &Snapshot,
    target: &MergeTarget,
    now: UnixTime,
) -> Result<Following> {
    if snapshot.state() != Some(SnapshotState::Merged)
        || snapshot.base_branch() != Some(&target.default_branch)
    {
        return Ok(Following::Not);
    }
    let Some(pr) = owned_pr(&db.state(), id, url)? else {
        return Ok(Following::Not);
    };
    let Some(commit) = snapshot.merge_commit() else {
        return Ok(Following::NoMergeCommit);
    };
    let merged = Merged::Pr(pr);
    start_lookup(db, id, &merged, commit, &target.default_branch, now);
    Ok(Following::Runs)
}

fn has_owned_merge(
    state: &State,
    id: &SpaceId,
    observations: &[(String, Snapshot)],
) -> Result<bool> {
    for (url, read) in observations {
        if read.state() == Some(SnapshotState::Merged) && owned_pr(state, id, url)?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

fn owned_pr(state: &State, id: &SpaceId, url: &str) -> Result<Option<ItemRef>> {
    Ok(owned_prs(state, id)?
        .map(|(_, pull)| pull)
        .find(|pull| pull.url() == url))
}

fn owned_prs(state: &State, id: &SpaceId) -> Result<impl Iterator<Item = (Relation, ItemRef)>> {
    let assigned = crate::linked::assigned_items(state, id, Some(ItemKind::Pr))?;
    let opened = crate::linked::recorded_items(state, id, Relation::Opened)?;
    let assigned = assigned.into_iter().map(|pull| (Relation::Assigned, pull));
    let opened = opened
        .into_iter()
        .filter(|item| item.kind() == LinkKind::Pr)
        .map(|item| (Relation::Opened, item.url));
    Ok(assigned.chain(opened))
}

pub fn start_lookup(
    tx: &Write<'_>,
    id: &SpaceId,
    merged: &Merged,
    commit: &CommitId,
    branch: &BranchName,
    now: UnixTime,
) {
    if tx
        .state()
        .get::<LookupKind>(&lookup_key(id, commit))
        .is_some()
    {
        return;
    }
    let lookup = MergeLookup {
        merged: match merged {
            Merged::Pr(pr) => Merged::Pr(pr.clone()),
            Merged::Push(remote) => Merged::Push(remote.clone()),
        },
        commit: commit.clone(),
        branch: branch.clone(),
        merged_at: now,
        looking: true,
        runs: Vec::new(),
    };
    tx.put(&LookupWriter::new(), StoredLookup::of(id, &lookup));
}

pub fn merge_update_pending(state: &State, id: &SpaceId) -> bool {
    let pending =
        |item: &ItemRef, kind| super::followed::pending_or_held(state, id, item.url(), kind);
    let prs = crate::pr::watched_prs(state, id);
    let lookups = state.find::<LookupKind>(&BY_SPACE, &Key::new(id.as_str()));
    prs.iter().any(|pr| pending(pr, UpdateKind::Merged))
        || lookups.flat_map(|lookup| &lookup.runs).any(|run| {
            pending(run, UpdateKind::CiCompleted)
                && crate::records::items::records_url(state, id, run.url())
        })
}

pub fn awaits_merge_runs(state: &State, id: &SpaceId) -> bool {
    (merge_lookups(state, id).iter())
        .any(|lookup| lookup.looking || any_running(state, id, &lookup.runs))
}

pub fn awaiting_merge_runs(state: &State, among: &Among) -> HashSet<SpaceId> {
    (among.ids().iter())
        .filter(|id| awaits_merge_runs(state, id))
        .cloned()
        .collect()
}

pub(crate) fn looking_spaces(state: &State) -> impl Iterator<Item = SpaceId> {
    (state.all::<LookupKind>())
        .filter(|lookup| lookup.state != LookupState::Ended)
        .map(|lookup| lookup.space_id.clone())
}

/// Where a newer head may have `superseded` a linked run, the lookup goes on
/// listing until the runs it linked are over, to link the run that follows a
/// cancelled one.
pub fn record_merge_runs(
    links: &Links,
    tx: &Write<'_>,
    id: &SpaceId,
    mut lookup: MergeLookup,
    listed: &Listed,
    now: UnixTime,
    superseded: bool,
) -> Result<()> {
    // A space being removed takes no links; its lookup goes with it.
    if !links.records.spaces().accepts_links(&tx.read(), id)? {
        return Ok(());
    }
    link_new_runs(links, tx, id, &mut lookup, &listed.runs)?;
    let state = tx.state();
    let looked = lookup.looking;
    let open = now < lookup.merged_at + LOOKUP_WINDOW;
    let fetching = listed.unfetched && now < lookup.merged_at + UNFETCHED_WAIT;
    lookup.looking &= open || (superseded && (fetching || any_running(&state, id, &lookup.runs)));
    if lookup.looking || any_running(&state, id, &lookup.runs) {
        save_lookup(tx, id, &lookup);
        return Ok(());
    }
    end_lookup(tx, id, &lookup, looked && lookup.runs.is_empty())
}

fn link_new_runs(
    links: &Links,
    db: &Write<'_>,
    id: &SpaceId,
    lookup: &mut MergeLookup,
    runs: &[Run],
) -> Result<()> {
    for run in runs {
        let Ok(url) = ItemRef::parse_kind(LinkKind::Ci, &run.url) else {
            continue;
        };
        if !lookup.runs.contains(&url) {
            link_merge_run(links, db, id, &url, run.workflow.as_deref())?;
            lookup.runs.push(url);
        }
    }
    Ok(())
}

/// The ended lookup stays, so a read that sees the merge later, such as a
/// cursor that held older updates back, starts none again.
fn end_lookup(tx: &Write<'_>, id: &SpaceId, lookup: &MergeLookup, found_none: bool) -> Result<()> {
    if found_none {
        let merge = MergeEvent {
            pr: lookup.merged.pr().map(str::to_owned),
            commit: lookup.commit.clone(),
        };
        events::record_no_merge_runs(tx, id, &merge)?;
    }
    let ended = StoredLookup {
        state: LookupState::Ended,
        ..StoredLookup::of(id, lookup)
    };
    tx.put(&LookupWriter::new(), ended);
    Ok(())
}

fn link_merge_run(
    service: &Links,
    tx: &Write<'_>,
    id: &SpaceId,
    url: &ItemRef,
    workflow: Option<&str>,
) -> Result<()> {
    if !crate::records::items::records_url(&tx.state(), id, url.url()) {
        service.record(tx, id, Relation::Related, LinkKind::Ci, url.url(), workflow)?;
        super::background::start_baseline(tx, id, url.url(), &Snapshot::default())?;
    }
    Ok(())
}

fn any_running(state: &State, id: &SpaceId, runs: &[ItemRef]) -> bool {
    (runs.iter()).any(|run| {
        !run_finished(state, id, run) && crate::records::items::records_url(state, id, run.url())
    })
}

fn run_finished(state: &State, id: &SpaceId, run: &ItemRef) -> bool {
    let watched = cursor_record(state, id, run.url());
    if watched.is_some_and(|record| record.snapshot.run_finished()) {
        return true;
    }
    let polled = observed_item(state, id, run.url());
    polled.is_some_and(|read| read.run_finished())
}

pub fn merge_lookups(state: &State, id: &SpaceId) -> Vec<MergeLookup> {
    let mut lookups: Vec<_> = (state.find::<LookupKind>(&BY_SPACE, &Key::new(id.as_str())))
        .filter(|lookup| lookup.state != LookupState::Ended)
        .map(StoredLookup::lookup)
        .collect();
    in_merge_order(&mut lookups);
    lookups
}

fn in_merge_order(lookups: &mut [MergeLookup]) {
    lookups.sort_by(|a, b| {
        (a.merged_at.cmp(&b.merged_at)).then_with(|| a.commit.as_str().cmp(b.commit.as_str()))
    });
}

fn save_lookup(tx: &Write<'_>, id: &SpaceId, lookup: &MergeLookup) {
    tx.put(&LookupWriter::new(), StoredLookup::of(id, lookup));
}

#[cfg(any(test, feature = "test-support"))]
pub fn backdate_lookups(tx: &Write<'_>, id: &SpaceId, merged_at: UnixTime) {
    for mut lookup in merge_lookups(&tx.state(), id) {
        lookup.merged_at = merged_at;
        save_lookup(tx, id, &lookup);
    }
}

#[cfg(test)]
mod tests;
