//! Whether work that starts from a repository's seed waits for the seed
//! build that waits for admission or runs, as
//! `docs/design/queue.md#work-that-waits-for-its-seed` says. Such work
//! waits only for a build that brings it build inputs no snapshot has.
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Result;
use shoal_daemon_base::log;
use shoal_git as git;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::model::{Repository, Workspace};
use shoal_refs::CommitId;

use super::{
    Layout,
    build::Build,
    builds::{Plan, SeedPlan},
    image::Fetch,
    starts::decide,
    state::Progress,
};
use crate::{Repositories, daemon::Daemon};

/// Where waiting work's worktree would start from a seed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkPlace {
    /// On the host, as a launch or a CI job without `[shoal, docker]`.
    Host,
    /// In the containers of a CI job's workspace, as a `[shoal, docker]`
    /// job.
    JobContainers,
}

/// A consumer of a repository's seed: the repository, the revision its
/// worktree checks out, such as a CI job's commit or a new workspace's
/// base, none for the default branch, and where the work runs.
pub(crate) type Consumer = (RepositoryId, Option<String>, WorkPlace);

/// Whether a consumer whose commit differs from each compatible snapshot's
/// in the files `from_snapshots`, and from the pending build's commit in
/// `from_pending`, waits for that build under `build`: the build brings
/// its build inputs and no snapshot has them.
pub(crate) fn awaits_build(
    build: &Build,
    from_snapshots: &[HashSet<String>],
    from_pending: &HashSet<String>,
) -> bool {
    let shares_inputs = |changed: &HashSet<String>| !changed.iter().any(|f| build.reads_input(f));
    shares_inputs(from_pending) && !from_snapshots.iter().any(shares_inputs)
}

/// How long a decision stands while its seed's generation stays. A named
/// revision may move meanwhile, which no generation follows.
const DECISION_LIFETIME: Duration = Duration::from_secs(60);

/// What the daemon decided about a consumer.
#[derive(Debug, Clone, Copy)]
struct Decision {
    /// The generation of the consumer's seed it was made under.
    generation: u64,
    decided_at: Instant,
    awaits: bool,
}

/// What the daemon decided about each consumer, by the generation of its
/// repository's seed it decided under. A seed's generation moves whenever
/// its snapshots or its pending build may have changed.
#[derive(Debug, Default)]
pub(crate) struct SeedWaits {
    decided: HashMap<Consumer, Decision>,
    generations: HashMap<RepositoryId, u64>,
    /// The consumers to decide under their repository's current generation.
    due: HashSet<Consumer>,
}

impl SeedWaits {
    /// Whether `consumer` waits, as last decided, marking it due at `now`
    /// when that decision predates its seed's generation or outlived
    /// [`DECISION_LIFETIME`]; none before any decision.
    pub(crate) fn lookup(&mut self, consumer: Consumer, now: Instant) -> Option<bool> {
        let generation = self.generation(&consumer.0);
        let decided = self.decided.get(&consumer).copied();
        let stale = |decision: Decision| {
            decision.generation < generation || now >= decision.decided_at + DECISION_LIFETIME
        };
        if decided.is_none_or(stale) {
            self.due.insert(consumer);
        }
        decided.map(|decision| decision.awaits)
    }

    /// Move the repository's generation on, so each consumer is decided
    /// again once looked up, and forget the consumers nobody looked up
    /// since the generation before.
    pub(crate) fn forget(&mut self, repository: &RepositoryId) {
        let generation = self.generations.entry(repository.clone()).or_default();
        *generation += 1;
        let current = *generation;
        self.decided
            .retain(|(of, _, _), decision| of != repository || decision.generation + 1 >= current);
    }

    /// The consumers due, each with the generation to decide it under.
    pub(crate) fn take_due(&mut self) -> Vec<(Consumer, u64)> {
        let due = std::mem::take(&mut self.due);
        (due.into_iter())
            .map(|consumer| {
                let generation = self.generation(&consumer.0);
                (consumer, generation)
            })
            .collect()
    }

    /// Keep that `consumer` `awaits` under `generation` from `now`, unless
    /// the generation moved on meanwhile. Returns whether that changes what
    /// a lookup answers, where an undecided consumer waits.
    pub(crate) fn record(
        &mut self,
        consumer: Consumer,
        (generation, now): (u64, Instant),
        awaits: bool,
    ) -> bool {
        if generation < self.generation(&consumer.0) {
            self.due.insert(consumer);
            return false;
        }
        let decision = Decision {
            generation,
            decided_at: now,
            awaits,
        };
        let previous = self.decided.insert(consumer, decision);
        previous.is_none_or(|previous| previous.awaits) != awaits
    }

    pub(crate) fn has_due(&self) -> bool {
        !self.due.is_empty()
    }

    fn generation(&self, repository: &RepositoryId) -> u64 {
        self.generations
            .get(repository)
            .copied()
            .unwrap_or_default()
    }
}

/// Decide the consumers that lookups found due, and wake the agent queue
/// when a decision changed, until the daemon ends.
pub async fn run(repositories: Arc<Repositories>, daemon: Arc<dyn Daemon>) {
    loop {
        repositories.seeds.waits_due().await;
        let deciding = repositories.decide_seed_waits(&*daemon);
        if repositories.slow_record.pass("seed waits", deciding).await {
            daemon.queue().seed_waits_changed();
        }
    }
}

impl Repositories {
    /// Whether work at `place` that checks out `revision` of `repository`,
    /// its default branch where none, and starts from its seed waits for
    /// the seed build that waits or runs. Without such a build nothing
    /// waits. A consumer not yet decided waits until [`run`] decides it,
    /// which this asks for.
    pub fn awaits_seed_build(
        &self,
        repository: &RepositoryId,
        revision: Option<&str>,
        place: WorkPlace,
    ) -> bool {
        let consumer = (repository.clone(), revision.map(str::to_owned), place);
        self.seeds.pending(repository) && self.seeds.lookup_wait(consumer)
    }

    /// Whether the preparation of the workspace `space` waits for its
    /// seed's pending build.
    pub fn prepares_for_seed_build(&self, space: &SpaceId) -> bool {
        self.seeds.is_preparing(space)
    }

    /// End the wait of the workspace `space`'s preparation for its seed's
    /// pending build, so the worktree starts without the seed. Its removal
    /// would otherwise wait for the build.
    pub fn stop_seed_wait(&self, space: &SpaceId) {
        self.seeds.stop_preparing(space);
    }

    /// Wait while the seed's pending build brings the new worktree of
    /// `workspace`, under its own `plan`, build inputs that no snapshot it
    /// may use has, so the worktree starts from that build's snapshot.
    /// Returns whether the worktree starts from the seed: a failed check
    /// starts it at once, and [`Self::stop_seed_wait`] without the seed.
    pub(super) async fn await_seed_build(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        plan: &Plan,
    ) -> bool {
        let name = &workspace.name;
        let preparing = self.seeds.preparing(&workspace.id);
        let mut moves = self.seeds.moves();
        loop {
            match (self.preparation_awaits(daemon, repo, plan, &workspace.path)).await {
                Ok(true) => {}
                Ok(false) => return true,
                Err(error) => {
                    log!("{name} starts without waiting for its seed build: {error:#}");
                    return true;
                }
            }
            if !preparing.is_waiting() {
                log!("{name} waits for the seed build that brings its build inputs");
                preparing.wait();
            }
            tokio::select! {
                moved = moves.changed() => {
                    if moved.is_err() {
                        return true;
                    }
                }
                () = preparing.stopped() => {
                    log!("{name} stopped waiting for its seed build and starts without it");
                    return false;
                }
            }
        }
    }

    /// Whether the worktree at `worktree`, under its own `plan`, waits for
    /// the seed's pending build, as [`Self::awaits_pending_build`] decides
    /// for its HEAD.
    async fn preparation_awaits(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        plan: &Plan,
        worktree: &Path,
    ) -> Result<bool> {
        if !self.seeds.pending(&repo.id) {
            return Ok(false);
        }
        let layout = Layout::of(repo);
        let seed = self.seed_plan(daemon, repo, &layout, Fetch::Local);
        let SeedPlan::Build(seed) = seed.await? else {
            return Ok(false);
        };
        let seed = *seed;
        let head = git::seed::head(worktree).await?;
        self.awaits_pending_build(repo, (&seed, plan), &head).await
    }

    /// Decide each consumer due. Returns whether a decision changed.
    async fn decide_seed_waits(&self, daemon: &dyn Daemon) -> bool {
        let mut changed = false;
        for ((repository, revision, place), generation) in self.seeds.take_due_waits() {
            let wait = self.seed_wait(daemon, &repository, revision.as_deref(), place);
            let awaits = match wait.await {
                Ok(awaits) => awaits,
                Err(error) => {
                    let revision = revision.as_deref().unwrap_or("the default branch");
                    log!("could not tell whether {revision} waits for its seed: {error:#}");
                    false
                }
            };
            let consumer = (repository, revision, place);
            changed |= self.seeds.record_wait(consumer, generation, awaits);
        }
        changed
    }

    /// Whether work at `place` and `revision` of `repository`, its default
    /// branch where none, waits for its seed's pending build under the
    /// seed's own settings, since its worktree is yet to be made. Work waits
    /// only for a build where it would start from the snapshot: on the
    /// host, or in an image for a job in its workspace's containers.
    async fn seed_wait(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
        revision: Option<&str>,
        place: WorkPlace,
    ) -> Result<bool> {
        let repo = self.repository(repository).await?;
        let layout = Layout::of(&repo);
        let SeedPlan::Build(plan) = (self.seed_plan(daemon, &repo, &layout, Fetch::Local)).await?
        else {
            return Ok(false);
        };
        let plan = *plan;
        if plan.place() != place {
            return Ok(false);
        }
        let target = match revision {
            Some(revision) => git::resolve_commit(&repo.path, revision, git::run).await?,
            None => git::seed::branch_commit(&repo.path, &plan.branch).await?,
        };
        self.awaits_pending_build(&repo, (&plan, &plan), &target)
            .await
    }

    /// Whether work at `target` under the `consumer` plan waits for the
    /// pending build of the seed under the `seed` plan, as [`awaits_build`]
    /// decides: never where the consumer's settings may not use what the
    /// seed builds.
    async fn awaits_pending_build(
        &self,
        repo: &Repository,
        (seed, consumer): (&Plan, &Plan),
        target: &CommitId,
    ) -> Result<bool> {
        if !decide::differences(&consumer.settings, &seed.settings).is_empty() {
            return Ok(false);
        }
        let Some(pending) = self.pending_commit(repo, seed).await? else {
            return Ok(false);
        };
        let from_pending =
            git::seed::changed_between(&repo.path, pending.as_str(), target.as_str()).await?;
        let from_snapshots = self.changes_from_snapshots(repo, consumer, target).await?;
        Ok(awaits_build(
            &consumer.settings.build,
            &from_snapshots,
            &from_pending,
        ))
    }

    /// The commit the seed's pending build builds: the running build's, or
    /// the default branch's tip for one that waits; none without either.
    async fn pending_commit(&self, repo: &Repository, plan: &Plan) -> Result<Option<CommitId>> {
        Ok(match self.seeds.progress(&repo.id) {
            Some(Progress::Building { .. }) => self.seeds.building_commit(&repo.id),
            Some(Progress::Behind) => {
                Some(git::seed::branch_commit(&repo.path, &plan.branch).await?)
            }
            Some(Progress::Current | Progress::Failed) | None => None,
        })
    }

    /// The files `target` differs in from the commit of each snapshot that
    /// work under `plan` may start from, leaving out those whose commit the
    /// repository lost.
    async fn changes_from_snapshots(
        &self,
        repo: &Repository,
        plan: &Plan,
        target: &CommitId,
    ) -> Result<Vec<HashSet<String>>> {
        let snapshots = {
            let slot = self.seeds.slot(&repo.id);
            let _reading = slot.snapshot().read().await;
            self.snapshots(&Layout::of(repo)).await?
        };
        let compatible = (snapshots.into_iter())
            .filter(|snapshot| decide::differences(&plan.settings, &snapshot.settings).is_empty());
        let mut changes = Vec::new();
        for snapshot in compatible {
            let commit = snapshot.commit.as_str();
            let changed = git::seed::changed_between(&repo.path, commit, target.as_str());
            if let Ok(changed) = changed.await {
                changes.push(changed);
            }
        }
        Ok(changes)
    }
}

#[cfg(test)]
mod tests;
