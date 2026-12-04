//! Following the default branch's CI runs for a space's merges under
//! `[pr] watch_merge_runs`. Each background poll runs a lookup for
//! [`LOOKUP_WINDOW`] and links the runs it finds as related.
use shoal_daemon_base::forge_access::ForgeAccess;
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result};
use shoal_core::git;
use shoal_daemon_base::log;
use shoal_forge::{
    capability::CapabilityRequests,
    ci::run_view::{MAX_RUNS, RunViewRequests},
    updates::Snapshot,
};
use shoal_forge_types::{
    ForgeRepo,
    capability::Capability,
    ci::{JobState, run_action::Run, run_view::RunFilter},
    items::{link::Selection, reference::ItemRef},
    repo::remote_url::RemoteUrl,
    updates::SnapshotState,
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{space_names::SpaceSelector, time::UnixTime};
use shoal_refs::CommitId;

use super::{
    followed::opened_open_prs,
    merge_lookups::{
        LOOKUP_WINDOW, Listed, MergeLookup, Merged, PushedMerge, UnseenPrs, awaits_merge_runs,
        merge_lookups, record_merge_runs, start_lookup, unseen_prs,
    },
    reads::Lookup,
};
use crate::{Links, daemon::Daemon, space::LinkSpace};

impl Links {
    /// Look up the runs of the commit a space's `shoal merge` pushed, where
    /// `[pr] watch_merge_runs` is on. It follows the first URL the merge was
    /// pushed to on a network host, since a local repository has no forge to
    /// list runs on.
    pub async fn follow_pushed_merge(
        &self,
        daemon: &dyn Daemon,
        pushed: PushedMerge,
    ) -> Result<()> {
        if (self.configured_merge_target(daemon, &pushed.space).await?).is_none() {
            return Ok(());
        }
        let on_host = |url: &String| {
            RemoteUrl::parse(url).is_some_and(|remote| ForgeRepo::location(&remote).is_ok())
        };
        let Some(remote) = pushed.remotes.iter().find(|url| on_host(url)).cloned() else {
            return Ok(());
        };
        let now = UnixTime::now();
        self.store
            .write(move |tx| {
                let merged = Merged::Push(remote);
                let (id, commit, branch) = (&pushed.space, &pushed.commit, &pushed.branch);
                start_lookup(tx, id, &merged, commit, branch, now)
            })
            .await
    }

    /// Run each lookup of the runs of the space's merges: list the runs of
    /// a merge commit while its window is open, link the new ones, and end
    /// the lookup once the window and the runs it linked are over. A lookup
    /// that fails is tried again by the next poll; the others go on.
    pub async fn follow_merge_runs(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: &LinkSpace,
    ) -> Result<()> {
        let id = space.id.to_owned();
        let lookups = self.store.read(move |db| merge_lookups(db, &id)).await?;
        if lookups.is_empty() {
            return Ok(());
        }
        let superseding = superseding(daemon, &space.id).await?;
        let mut failure = None;
        let mut unfetched = false;
        for lookup in lookups {
            match (self.follow_merge_lookup(&space.id, lookup, superseding.as_ref())).await {
                Ok(listed) => unfetched |= listed,
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        // The sync fetches the commits whose ancestry the next poll needs.
        if let Some(superseding) = superseding.filter(|_| unfetched) {
            daemon.repositories().request_sync(&superseding.repository);
        }
        failure.map_or(Ok(()), Err)
    }

    /// Run the lookup, returning whether its listing named a commit the
    /// checkout lacks.
    async fn follow_merge_lookup(
        self: &Arc<Self>,
        id: &SpaceId,
        lookup: MergeLookup,
        superseding: Option<&Superseding>,
    ) -> Result<bool> {
        let now = UnixTime::now();
        let listed = match lookup.looking {
            true => self.merge_runs(&lookup, now, superseding).await?,
            false => Listed::default(),
        };
        let unfetched = listed.unfetched;
        let (id, links, superseded) = (id.to_owned(), self.clone(), superseding.is_some());
        (self.store)
            .write(move |tx| record_merge_runs(&links, tx, &id, lookup, &listed, now, superseded))
            .await?;
        Ok(unfetched)
    }

    /// The default branch's runs for the lookup's merge, read as the user at
    /// `now`; none where the forge reads no runs. Those are the runs of the
    /// merge commit, or under `superseding` each workflow's first run that
    /// counts on a commit that contains it.
    async fn merge_runs(
        &self,
        lookup: &MergeLookup,
        now: UnixTime,
        superseding: Option<&Superseding>,
    ) -> Result<Listed> {
        let Some(forge) = lookup_forge(&self.forges, lookup, now).await? else {
            return Ok(Listed::default());
        };
        if !forge.supports(Capability::ReadRuns) {
            return Ok(Listed::default());
        }
        let filter = RunFilter {
            branch: Some(lookup.branch.to_string()),
            workflow: None,
            commit: superseding.is_none().then(|| lookup.commit.clone()),
            // A lookup keeps the runs earlier listings linked, and the newest
            // come first, so one listing misses a run only when more than
            // it holds start between two polls.
            limit: MAX_RUNS,
        };
        let runs = (forge.list_runs(&self.forges.user_account(), &filter).await)
            .with_context(|| format!("could not list the CI runs of {}", lookup.commit))?;
        match superseding {
            Some(superseding) => {
                first_containing(&superseding.checkout, &lookup.commit, runs).await
            }
            None => Ok(Listed {
                runs,
                unfetched: false,
            }),
        }
    }

    /// The PRs the space `id` links as opened, and does not watch, that the
    /// background poll reads for their merges, where `[pr] watch_merge_runs`
    /// is on, or for their conflicts, where `[ci] cancel_on_conflict` is:
    /// those no poll has seen merged or closed.
    pub async fn opened_prs_to_follow(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Vec<ItemRef>> {
        let space = id.to_owned();
        let opened = (self.store)
            .read(move |db| opened_open_prs(db, &space))
            .await?;
        if opened.is_empty() {
            return Ok(Vec::new());
        }
        let follows_merges = (self.configured_merge_target(daemon, id).await?).is_some();
        if !follows_merges && !self.cancels_on_conflict(daemon, id).await? {
            return Ok(Vec::new());
        }
        Ok(opened)
    }

    /// Whether a PR whose merges the space `id` follows may have merged
    /// without a read of Shoal's own seeing it. That read starts the lookup
    /// of the merge's runs, so PR cleanup waits for it.
    pub async fn merge_unseen(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        let unseen = self.unseen_prs(daemon, id).await?;
        Ok(!unseen.watched.is_empty() || self.any_merged(unseen.opened).await?)
    }

    /// Whether a PR [`Self::merge_unseen`] counts did merge, as the forge
    /// reports it now. Merged cleanup waits only for such a PR, so a PR left
    /// open keeps nothing.
    pub async fn merged_unseen(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        let unseen = self.unseen_prs(daemon, id).await?;
        let prs = [unseen.watched, unseen.opened].concat();
        self.any_merged(prs).await
    }

    async fn any_merged(&self, prs: Vec<ItemRef>) -> Result<bool> {
        if prs.is_empty() {
            return Ok(false);
        }
        let prs = prs.into_iter().map(Lookup::from).collect();
        let reads = (self.item_activity(prs, &Selection::default())).await?;
        let merged = |read: &Snapshot| read.state() == Some(SnapshotState::Merged);
        Ok(reads.iter().any(|(_, read)| merged(read)))
    }

    /// The PRs whose merges the space `id` follows that no read of Shoal's
    /// own has seen merge or close, where `[pr] watch_merge_runs` is on.
    async fn unseen_prs(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<UnseenPrs> {
        if (self.configured_merge_target(daemon, id).await?).is_none() {
            return Ok(UnseenPrs::default());
        }
        let id = id.to_owned();
        self.store
            .read(move |db| {
                Ok(UnseenPrs {
                    watched: unseen_prs(db, &id)?,
                    opened: opened_open_prs(db, &id)?,
                })
            })
            .await
    }

    /// Whether the space `id` looks for the runs of a merge or follows one
    /// it linked that has not finished.
    pub async fn awaits_merge_runs(&self, id: &SpaceId) -> Result<bool> {
        let id = id.to_owned();
        self.store.read(move |db| awaits_merge_runs(db, &id)).await
    }
}

/// How a space follows its merges where `[ci] cancel_superseded` cancels
/// the default branch's runs that a newer head superseded: the registered
/// checkout of `repository`, whose history tells the commits that contain a
/// merge.
struct Superseding {
    repository: RepositoryId,
    checkout: PathBuf,
}

/// How the space `id` follows its merges past superseded runs, where its
/// repository cancels them. The sync that cancels reads the registered
/// checkout's settings, never the space's, so this reads them too.
async fn superseding(daemon: &dyn Daemon, id: &SpaceId) -> Result<Option<Superseding>> {
    let space = daemon.spaces().space(&SpaceSelector::id(id)).await?;
    let Some(repository) = space.repository_id().cloned() else {
        return Ok(None);
    };
    let settings = daemon.settings().repository_settings(&repository).await?;
    if !settings.ci.cancel_superseded {
        return Ok(None);
    }
    let checkout = daemon.repositories().repository(&repository).await?.path;
    Ok(Some(Superseding {
        repository,
        checkout,
    }))
}

/// Each workflow's first run among `runs`, listed newest first, on a
/// commit whose history in `checkout` holds `merge`. A cancelled run that a
/// later one follows is passed over, since a newer head superseded it; the
/// last one stands, as how its workflow's runs ended. A run on a commit the
/// checkout lacks is left for a later listing, once a sync fetched it.
async fn first_containing(checkout: &Path, merge: &CommitId, runs: Vec<Run>) -> Result<Listed> {
    let mut contains: HashMap<CommitId, Option<bool>> = HashMap::new();
    let mut by_workflow: BTreeMap<Option<String>, Vec<Run>> = BTreeMap::new();
    for run in runs.into_iter().rev() {
        let Some(commit) = run.commit.clone() else {
            continue;
        };
        let contained = match contains.get(&commit) {
            Some(contained) => *contained,
            None => {
                let contained = ancestry(checkout, &commit, merge).await?;
                *contains.entry(commit).or_insert(contained)
            }
        };
        if contained == Some(true) {
            by_workflow
                .entry(run.workflow.clone())
                .or_default()
                .push(run);
        }
    }
    let first = |runs: Vec<Run>| {
        let last = runs.len().saturating_sub(1);
        (runs.into_iter().enumerate())
            .find(|(index, run)| *index == last || run.state != JobState::Cancelled)
            .map(|(_, run)| run)
    };
    Ok(Listed {
        runs: by_workflow.into_values().filter_map(first).collect(),
        unfetched: contains.values().any(Option::is_none),
    })
}

/// Whether the history of `commit` in `checkout` holds `merge`; `None`
/// while the checkout lacks `commit`.
async fn ancestry(checkout: &Path, commit: &CommitId, merge: &CommitId) -> Result<Option<bool>> {
    if !git::has_commit(checkout, commit.as_str()).await? {
        return Ok(None);
    }
    Ok(Some(git::contains(checkout, commit, merge).await?))
}

/// The forge that lists the lookup's runs at `now`. Finding a pushed
/// remote's forge that fails is tried again by the next poll until the
/// lookup's window ends; after that there is none, so a remote on a host
/// that serves no forge ends the lookup instead of keeping the space.
async fn lookup_forge(
    forges: &ForgeAccess,
    lookup: &MergeLookup,
    now: UnixTime,
) -> Result<Option<ForgeRepo>> {
    let remote = match &lookup.merged {
        Merged::Pr(pr) => return Ok(Some(forges.item_forge(pr).await?)),
        Merged::Push(remote) => remote,
    };
    match forges.forge(remote).await {
        Ok(forge) => Ok(Some(forge)),
        Err(error) if now >= lookup.merged_at + LOOKUP_WINDOW => {
            log!("no forge lists the CI runs of {}: {error:#}", lookup.commit);
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;
