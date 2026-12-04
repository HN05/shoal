//! The stored lookups of the default branch's CI runs for the merges a
//! space follows.
use shoal_store::Write;
use shoal_store::among::Among;
use shoal_store::records::Json;
use std::collections::HashSet;
use std::time::Duration;

use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};
use shoal_core::git::{self, default_branch::DefaultBranchLookup};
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
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    events::MergeEvent, model::Relation, space_names::SpaceSelector, time::UnixTime,
};
use shoal_refs::{BranchName, CommitId};

use super::{cursor::cursor_record, followed::observed_item};
use crate::{Links, daemon::Daemon};

shoal_store::stored_record! {
    /// A merge's lookup beside its space, its merge, its commit and its
    /// lifecycle: the branch, the time of the merge and the default
    /// branch's runs the lookup found.
    LookupRecord(StoredLookup) in merge_runs.record;
    schema = crate::SCHEMA;
    samples = vec![
        StoredLookup {
            branch: BranchName::from("main"),
            merged_at: UnixTime::from_seconds(1),
            runs: vec!["https://forge.example/team/repo/actions/runs/3".parse().unwrap()],
        },
        StoredLookup {
            branch: BranchName::from("main"),
            merged_at: UnixTime::from_seconds(1),
            runs: Vec::new(),
        },
    ];
}

#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
struct StoredLookup {
    branch: BranchName,
    merged_at: UnixTime,
    runs: Vec<ItemRef>,
}

impl StoredLookup {
    fn of(lookup: &MergeLookup) -> Json<LookupRecord> {
        Json::new(Self {
            branch: lookup.branch.clone(),
            merged_at: lookup.merged_at,
            runs: lookup.runs.clone(),
        })
    }
}

/// How long after a merge Shoal looks for the default branch's runs for its
/// commit. A run that has not started by then is not coming.
pub const LOOKUP_WINDOW: Duration = Duration::from_secs(10 * 60);

/// How long after a merge a lookup under `[ci] cancel_superseded` keeps
/// listing while the checkout lacks a listed run's commit, so that a sync
/// fetches it and the run's ancestry is known. A commit that never comes,
/// such as one force-pushed away, holds the space no longer.
pub const UNFETCHED_WAIT: Duration = Duration::from_secs(60 * 60);

/// What a lookup's listing found: the runs to link, and whether a listed
/// run's commit is missing from the checkout, so whether it contains the
/// merge is unknown until a sync fetches it.
#[derive(Default)]
pub struct Listed {
    pub runs: Vec<Run>,
    pub unfetched: bool,
}

/// What the merge update of a PR whose merge commit the forge did not
/// report adds.
pub const UNFOLLOWED_MERGE: &str = "Shoal cannot follow the default branch's CI runs \
    for this merge: the forge reported no merge commit";

/// The branch whose runs a space's merges are followed on: its repository's
/// default branch, where `[pr] watch_merge_runs` is on.
#[derive(Clone)]
pub struct MergeTarget {
    pub default_branch: BranchName,
}

/// A merge of a space's branch that `shoal merge` pushed to the default
/// branch's upstream.
pub struct PushedMerge {
    pub space: SpaceId,
    pub remotes: Vec<String>,
    pub branch: BranchName,
    pub commit: CommitId,
}

/// What a lookup follows the merge of, whose forge lists its runs.
pub enum Merged {
    Pr(ItemRef),
    /// A merge `shoal merge` pushed to the remote at this URL.
    Push(String),
}

impl Merged {
    /// The PR's URL and the remote's, as the store records them.
    pub(crate) fn columns(&self) -> (Option<&str>, Option<&str>) {
        match self {
            Self::Pr(pr) => (Some(pr.url()), None),
            Self::Push(remote) => (None, Some(remote)),
        }
    }
}

/// A space's lookup of the runs of one merge, as the store records it.
pub struct MergeLookup {
    pub merged: Merged,
    pub commit: CommitId,
    pub branch: BranchName,
    pub merged_at: UnixTime,
    /// Whether no listing has run since the lookup's window ended.
    pub looking: bool,
    pub runs: Vec<ItemRef>,
}

impl Links {
    /// Where the merges among `observations` of the space `id`'s items are
    /// followed, when one shows a PR merged and its repository follows
    /// merge runs. A failure to tell fails the recording of the
    /// observations, so the next read follows the merge it shows.
    pub async fn merge_target(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        observations: &[(String, Snapshot)],
    ) -> Result<Option<MergeTarget>> {
        let merged = |snapshot: &Snapshot| snapshot.state() == Some(SnapshotState::Merged);
        if !observations.iter().any(|(_, snapshot)| merged(snapshot)) {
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

/// Follow the merge `record` newly reports for the PR at `url`, as
/// [`follow_merge`] does, and say in the merge's update when the forge
/// reported no merge commit to follow.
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

/// The PRs whose merges a space follows that no read of Shoal's own has
/// seen merge or close.
#[derive(Default)]
pub struct UnseenPrs {
    pub watched: Vec<ItemRef>,
    /// Those it links as opened, and does not watch.
    pub opened: Vec<ItemRef>,
}

/// How a space follows the merge of a PR.
#[derive(Debug, PartialEq, Eq)]
pub enum Following {
    /// It does not: the space neither watches the PR nor links it as
    /// opened, or it merged into another branch.
    Not,
    /// It looks up the runs of the merge commit.
    Runs,
    /// It cannot: the forge reported no merge commit.
    NoMergeCommit,
}

/// Look up the runs of the merge commit `snapshot` shows for the PR at
/// `url` from `now`, when the space `id` follows the PR, it merged into
/// `target`'s branch and no lookup already does.
pub fn follow_merge(
    db: &Write<'_>,
    id: &SpaceId,
    url: &str,
    snapshot: &Snapshot,
    target: &MergeTarget,
    now: UnixTime,
) -> Result<Following> {
    if snapshot.base_branch() != Some(&target.default_branch) {
        return Ok(Following::Not);
    }
    let Some(pr) = followed_pr(db, id, url)? else {
        return Ok(Following::Not);
    };
    let Some(commit) = snapshot.merge_commit() else {
        return Ok(Following::NoMergeCommit);
    };
    let merged = Merged::Pr(pr);
    start_lookup(db, id, &merged, commit, &target.default_branch, now)?;
    Ok(Following::Runs)
}

/// The PR at `url`, when the space `id` watches it or links it as opened.
pub(crate) fn followed_pr(
    db: &rusqlite::Connection,
    id: &SpaceId,
    url: &str,
) -> Result<Option<ItemRef>> {
    let watched = crate::linked::assigned_items(db, id, Some(ItemKind::Pr))?;
    let opened = crate::linked::recorded_items(db, id, Relation::Opened)?;
    let opened = opened.into_iter().map(|item| item.url);
    Ok(watched
        .into_iter()
        .chain(opened)
        .find(|pull| pull.url() == url))
}

/// Look up the runs of `commit` on `branch`, which `merged` left there at
/// `now`, for the space `id`, unless a lookup of that commit already does.
pub fn start_lookup(
    db: &Write<'_>,
    id: &SpaceId,
    merged: &Merged,
    commit: &CommitId,
    branch: &BranchName,
    now: UnixTime,
) -> Result<()> {
    let (pr, remote) = merged.columns();
    let record = Json::<LookupRecord>::new(StoredLookup {
        branch: branch.clone(),
        merged_at: now,
        runs: Vec::new(),
    });
    db.execute(
        "INSERT INTO merge_runs(space_id,pr_url,remote_url,merge_commit,record)
         VALUES (?1,?2,?3,?4,?5) ON CONFLICT DO NOTHING",
        params![id, pr, remote, commit, record],
    )?;
    Ok(())
}

/// Whether the space `id` looks for the runs of a merge or follows one it
/// linked that has not finished.
pub fn awaits_merge_runs(db: &rusqlite::Connection, id: &SpaceId) -> Result<bool> {
    for lookup in merge_lookups(db, id)? {
        if lookup.looking || any_running(db, id, &lookup.runs)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The spaces `among` covers for which [`awaits_merge_runs`] holds.
pub fn awaiting_merge_runs(db: &rusqlite::Connection, among: &Among) -> Result<HashSet<SpaceId>> {
    let sql = format!(
        "SELECT DISTINCT space_id FROM merge_runs WHERE NOT ended AND {}",
        Among::condition("space_id")
    );
    let looking: Vec<SpaceId> = db
        .prepare_cached(&sql)?
        .query_map([among], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut awaiting = HashSet::new();
    for id in looking {
        if awaits_merge_runs(db, &id)? {
            awaiting.insert(id);
        }
    }
    Ok(awaiting)
}

/// The PRs the space `id` watches that neither the background poll's
/// baseline nor its watch cursor shows merged or closed.
pub fn unseen_prs(db: &rusqlite::Connection, id: &SpaceId) -> Result<Vec<ItemRef>> {
    let mut unseen = Vec::new();
    for pull in crate::linked::assigned_items(db, id, Some(ItemKind::Pr))? {
        let polled = observed_item(db, id, pull.url())?;
        let watched = cursor_record(db, id, pull.url())?;
        if !polled.is_some_and(|read| read.concluded())
            && !watched.is_some_and(|record| record.snapshot.concluded())
        {
            unseen.push(pull);
        }
    }
    Ok(unseen)
}

/// Link the `listed` runs of `lookup` the space `id` has not linked, and
/// end the lookup at `now` once its window and the runs it linked are
/// over. Where a newer head may have `superseded` a linked run, the lookup
/// goes on listing until the runs it linked are over, to link the run that
/// follows a cancelled one, and for [`UNFETCHED_WAIT`] while a listed run's
/// commit is unfetched.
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
    if !links.records.spaces().accepts_links(tx, id)? {
        return Ok(());
    }
    link_new_runs(links, tx, id, &mut lookup, &listed.runs)?;
    let looked = lookup.looking;
    let open = now < lookup.merged_at + LOOKUP_WINDOW;
    let fetching = listed.unfetched && now < lookup.merged_at + UNFETCHED_WAIT;
    lookup.looking &= open || (superseded && (fetching || any_running(tx, id, &lookup.runs)?));
    if lookup.looking || any_running(tx, id, &lookup.runs)? {
        return save_lookup(tx, id, &lookup);
    }
    end_lookup(tx, id, &lookup, looked && lookup.runs.is_empty())
}

/// Link each of `runs` that `lookup` has not linked to the space `id`, and
/// record it as the lookup's.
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

/// End the space `id`'s `lookup`, recording that no run started for its
/// merge when it `found_none`. The ended lookup stays, so a read that sees
/// the merge later, such as a cursor that held older updates back, starts
/// none again.
fn end_lookup(db: &Write<'_>, id: &SpaceId, lookup: &MergeLookup, found_none: bool) -> Result<()> {
    if found_none {
        let merge = MergeEvent {
            pr: (lookup.merged.columns().0).map(str::to_owned),
            commit: lookup.commit.clone(),
        };
        events::record_no_merge_runs(db, id, &merge)?;
    }
    db.execute(
        "UPDATE merge_runs SET looking=0, ended=1 WHERE space_id=?1 AND merge_commit=?2",
        params![id, lookup.commit],
    )?;
    Ok(())
}

/// Link the run at `url` of `workflow` to the space `id` as related, unless
/// it links the run already.
fn link_merge_run(
    service: &Links,
    db: &Write<'_>,
    id: &SpaceId,
    url: &ItemRef,
    workflow: Option<&str>,
) -> Result<()> {
    if !links(db, id, url)? {
        service.record(db, id, Relation::Related, LinkKind::Ci, url.url(), workflow)?;
    }
    Ok(())
}

fn links(db: &rusqlite::Connection, id: &SpaceId, url: &ItemRef) -> Result<bool> {
    Ok(db
        .query_row(
            "SELECT 1 FROM space_items WHERE space_id=?1 AND url=?2",
            params![id, url],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Whether the space `id` still links one of `runs` that it has not seen
/// finish.
fn any_running(db: &rusqlite::Connection, id: &SpaceId, runs: &[ItemRef]) -> Result<bool> {
    for run in runs {
        if !run_finished(db, id, run)? && links(db, id, run)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether a read of the space `id` saw the run at `url` finish: its watch
/// cursor's, or the background poll's own, which no delivery the agent has
/// not taken holds back.
fn run_finished(db: &rusqlite::Connection, id: &SpaceId, run: &ItemRef) -> Result<bool> {
    let watched = cursor_record(db, id, run.url())?;
    if watched.is_some_and(|record| record.snapshot.run_finished()) {
        return Ok(true);
    }
    let polled = observed_item(db, id, run.url())?;
    Ok(polled.is_some_and(|read| read.run_finished()))
}

/// The lookups of the space `id` that have not ended, oldest merge first.
pub fn merge_lookups(db: &rusqlite::Connection, id: &SpaceId) -> Result<Vec<MergeLookup>> {
    let mut statement = db.prepare(
        "SELECT pr_url, remote_url, merge_commit, looking, record
         FROM merge_runs WHERE space_id=?1 AND NOT ended",
    )?;
    let rows = statement.query_map([id], |row| {
        let stored = row.get::<_, Json<LookupRecord>>(4)?.into_inner();
        Ok(MergeLookup {
            merged: merged(row)?,
            commit: row.get(2)?,
            branch: stored.branch,
            merged_at: stored.merged_at,
            looking: row.get(3)?,
            runs: stored.runs,
        })
    })?;
    let mut lookups = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    in_merge_order(&mut lookups);
    Ok(lookups)
}

/// Order `lookups` by their merges' times, then by their commits.
fn in_merge_order(lookups: &mut [MergeLookup]) {
    lookups.sort_by(|a, b| {
        (a.merged_at.cmp(&b.merged_at)).then_with(|| a.commit.as_str().cmp(b.commit.as_str()))
    });
}

/// What the lookup in `row` follows the merge of, from its `pr_url` and
/// `remote_url`, of which the store holds exactly one.
fn merged(row: &rusqlite::Row<'_>) -> rusqlite::Result<Merged> {
    match row.get::<_, Option<ItemRef>>("pr_url")? {
        Some(pr) => Ok(Merged::Pr(pr)),
        None => Ok(Merged::Push(row.get("remote_url")?)),
    }
}

fn save_lookup(db: &Write<'_>, id: &SpaceId, lookup: &MergeLookup) -> Result<()> {
    db.execute(
        "UPDATE merge_runs SET looking=?3, record=?4 WHERE space_id=?1 AND merge_commit=?2",
        params![id, lookup.commit, lookup.looking, StoredLookup::of(lookup)],
    )?;
    Ok(())
}

/// Move the start of each lookup of the space `id` to `merged_at`.
#[cfg(any(test, feature = "test-support"))]
pub fn backdate_lookups(db: &Write<'_>, id: &SpaceId, merged_at: UnixTime) -> Result<()> {
    for mut lookup in merge_lookups(db, id)? {
        lookup.merged_at = merged_at;
        save_lookup(db, id, &lookup)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
