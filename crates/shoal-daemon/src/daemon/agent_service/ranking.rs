//! The snapshot the agent queue's policy ranks, built from the store, what
//! the daemon keeps in memory and the repositories' settings.
use crate::{
    config::Effective,
    daemon::{Manager, approvals::Target},
};
use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Ranking;
use shoal_agents::queue::ranking::entries::{Lookups, SeedConsumer, waiting};
use shoal_agents::queue::{pooled::PooledOffer, state::WaitingOneShot};
use shoal_forge_types::ci::runner::JobRun;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{model::in_workspace_containers, rank::CarriedRank};
use shoal_repositories::{Repositories, seed::waits::WorkPlace};
use shoal_schedule::snapshot::Snapshot;
use shoal_spaces::workspace::{SeededRevision, seeded_revision};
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
        let command_waits = self.agents.agent_queue().command_waits();
        let leases = self.leases.waiters();
        let repositories = self.repositories.clone();
        let (mut snapshot, labelled, areas) = (self.store)
            .read(move |tx| {
                Ok((
                    snapshot(tx, (&jobs, &pooled), &oneshots, &leases, &repositories)?,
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
        snapshot.command_waits = command_waits;
        Ok(snapshot)
    }

    /// The rank the work of `space` carries to another machine, as this
    /// machine's queue ranks the space: its priority, its own tier and when
    /// it was created.
    pub(crate) async fn carried_rank(&self, space: &SpaceId) -> Result<CarriedRank> {
        let id = space.clone();
        let (mut ranked, labelled) = (self.store)
            .read(move |tx| {
                let mut labelled = spaces::labelled(tx)?;
                labelled.retain(|labelled| labelled.id == id);
                Ok((spaces::ranked(tx)?, labelled))
            })
            .await?;
        let repositories = labelled.iter().map(|space| space.repository.clone());
        let settings = self.settings_of(repositories.collect()).await;
        spaces::prioritize(&mut ranked, spaces::label_priorities(labelled, &settings));
        let ranked =
            (ranked.remove(space)).with_context(|| format!("no space {space} ranks here"))?;
        Ok(CarriedRank {
            priority: ranked.priority,
            tier: ranked.tier,
            created_at: ranked.created_at,
        })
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
    repositories: &Repositories,
) -> Result<Snapshot> {
    let conflicting = |run: &JobRun| conflicting(tx.state(), run);
    let awaited_seeds = |repository: &RepositoryId, consumer: SeedConsumer<'_>| {
        awaited_seeds(tx.state(), repositories, repository, consumer)
    };
    let lookups = Lookups {
        conflicting: &conflicting,
        awaited_seeds: &awaited_seeds,
    };
    let mut entries = waiting(tx.state(), jobs, &lookups, oneshots)?;
    let arrived = entries.len();
    for (index, offer) in pooled.iter().enumerate() {
        entries.push(offer.ranked(arrived + index, &conflicting)?);
    }
    let mut ranked = spaces::ranked(tx)?;
    for (id, space) in pooled.iter().filter_map(PooledOffer::carried_space) {
        ranked.entry(id).or_insert(space);
    }
    for (id, space) in &mut ranked {
        space.awaits_seed |= !repositories.prepares_for_seed_build(id).is_empty();
    }
    Ok(Snapshot {
        entries,
        spaces: ranked,
        edges: edges::waits(tx, leases)?,
        occupied: HashMap::new(),
        running: Default::default(),
        command_waits: Vec::new(),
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

/// The caches of `repository` whose seed build, which waits or runs,
/// `consumer`'s work waits for.
fn awaited_seeds(
    state: &State,
    repositories: &Repositories,
    repository: &RepositoryId,
    consumer: SeedConsumer<'_>,
) -> Result<Vec<String>> {
    let preparing = |space: &SpaceId| repositories.prepares_for_seed_build(space);
    let seeded = |space: &SpaceId| seeded_revision(state, space);
    Ok(match seed_wait_of(consumer, preparing, seeded)? {
        SeedWait::None => Vec::new(),
        SeedWait::Preparing(caches) => caches,
        SeedWait::At(revision, place) => {
            repositories.awaited_seed_builds(repository, revision.as_deref(), place)
        }
    })
}

/// What decides whether a waiting entry waits for its seed build.
#[derive(Debug, PartialEq, Eq)]
enum SeedWait {
    /// It starts from no seed, or from one whose revision only its
    /// creation reads.
    None,
    /// Its worktree's preparation waits for the builds of these caches.
    Preparing(Vec<String>),
    /// The answer for its revision, the default branch where none, and
    /// where it runs.
    At(Option<String>, WorkPlace),
}

/// What decides the seed wait of `consumer`, whose space's preparation
/// waits where `preparing` says and whose pending worktree checks out what
/// `seeded` reads.
fn seed_wait_of(
    consumer: SeedConsumer<'_>,
    preparing: impl Fn(&SpaceId) -> Vec<String>,
    seeded: impl Fn(&SpaceId) -> Result<Option<SeededRevision>>,
) -> Result<SeedWait> {
    Ok(match consumer {
        SeedConsumer::Job(job) => {
            let place = match in_workspace_containers(&job.job.labels) {
                true => WorkPlace::JobContainers,
                false => WorkPlace::Host,
            };
            SeedWait::At(Some(job.run.commit.to_string()), place)
        }
        SeedConsumer::Launch(space) => match preparing(space) {
            caches if !caches.is_empty() => SeedWait::Preparing(caches),
            _ => match seeded(space)? {
                None => SeedWait::None,
                Some(SeededRevision::DefaultBranch) => SeedWait::At(None, WorkPlace::Host),
                Some(SeededRevision::Named(revision)) => {
                    SeedWait::At(Some(revision), WorkPlace::Host)
                }
            },
        },
    })
}

impl Ranking for Manager {
    fn ranking_snapshot(&self) -> BoxFuture<'_, Result<Snapshot>> {
        Box::pin(self.ranking_snapshot())
    }
}

#[cfg(test)]
mod tests;
