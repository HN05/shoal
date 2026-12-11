//! The snapshot the agent queue's policy ranks, built from the store, what
//! the daemon keeps in memory and the repositories' settings.
use crate::{
    config::Effective,
    daemon::{Manager, approvals::Target},
};
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Ranking;
use shoal_agents::queue::{pooled::PooledOffer, state::WaitingOneShot};
use shoal_forge_types::ci::runner::JobRun;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_schedule::snapshot::Snapshot;
use shoal_store::{Read, State};
use std::collections::{HashMap, hash_map};

mod areas;
mod edges;
mod labels;
mod spaces;

impl Manager {
    /// What ranking reads now: this machine's own entries and the pooled
    /// starts and CI jobs the hub offers it, which its queue ranks among
    /// them.
    pub(super) async fn ranking_snapshot(&self) -> Result<Snapshot> {
        let jobs = self.runner.waiting_job_spaces(self).await?;
        let pooled = self.pooled_offers().await?;
        let oneshots = self.agents.agent_queue().waiting_oneshots();
        let leases = self.leases.waiters();
        let (mut snapshot, labelled, areas) = (self.store)
            .read(move |tx| {
                Ok((
                    snapshot(tx, (&jobs, &pooled), &oneshots, &leases)?,
                    spaces::labelled(tx)?,
                    areas::labels(tx)?,
                ))
            })
            .await?;
        let repositories = (labelled.iter().map(|space| space.repository.clone()))
            .chain(areas.repositories())
            .collect();
        let settings = self.settings_of(repositories).await;
        let priorities = spaces::label_priorities(labelled, &settings);
        spaces::prioritize(&mut snapshot.spaces, priorities);
        areas::place(&mut snapshot, areas, &settings);
        Ok(snapshot)
    }

    /// The settings of each of `repositories`, none for one whose settings
    /// do not resolve, so that its config, which every command there
    /// reports, holds up no other repository's work.
    async fn settings_of(&self, repositories: Vec<RepositoryId>) -> Settings {
        let mut settings = Settings::new();
        for repository in repositories {
            if let hash_map::Entry::Vacant(vacant) = settings.entry(repository) {
                let resolved = self
                    .repositories
                    .repository_settings(vacant.key())
                    .await
                    .ok();
                vacant.insert(resolved);
            }
        }
        settings
    }
}

/// The settings of the repositories ranking reads, none for one whose
/// settings do not resolve.
type Settings = HashMap<RepositoryId, Option<Effective>>;

/// What ranking reads now, with the spaces each waiting job serves now by
/// its entry's ID in `jobs`, the `pooled` offers after this machine's own
/// entries, the `oneshots` waiting for admission and the spaces waiting
/// for the `leases` they queue for.
fn snapshot(
    tx: &Read<'_>,
    (jobs, pooled): (&HashMap<QueueEntryId, Vec<SpaceId>>, &[PooledOffer]),
    oneshots: &[WaitingOneShot],
    leases: &[(Target, SpaceId)],
) -> Result<Snapshot> {
    let conflicting = |run: &JobRun| conflicting(tx.state(), run);
    let mut entries =
        shoal_agents::queue::ranking::entries::waiting(tx.state(), jobs, &conflicting, oneshots)?;
    let arrived = entries.len();
    for (index, offer) in pooled.iter().enumerate() {
        entries.push(offer.ranked(arrived + index, &conflicting)?);
    }
    Ok(Snapshot {
        entries,
        spaces: spaces::ranked(tx)?,
        edges: edges::waits(tx, leases)?,
        occupied: HashMap::new(),
        running: Default::default(),
    })
}

/// Whether `run` is on a PR head that a space's poll reported conflicting
/// with its base.
fn conflicting(state: &State, run: &JobRun) -> Result<bool> {
    let Some(pull) = run.pull_item()? else {
        return Ok(false);
    };
    Ok(shoal_links::wait::followed::conflict_reported(
        state,
        &pull,
        &run.commit,
    ))
}

impl Ranking for Manager {
    fn ranking_snapshot(&self) -> BoxFuture<'_, Result<Snapshot>> {
        Box::pin(self.ranking_snapshot())
    }
}

#[cfg(test)]
mod tests;
