use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Result;
use shoal_core::config::repo::NeededCache;
use shoal_daemon_base::log;
use shoal_git as git;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    model::{Repository, Workspace},
    time::UnixTime,
};
use shoal_refs::CommitId;
use shoal_schedule::warmth::{self, AwaitedWarming, Demand};

use super::{
    Layout,
    build::Build,
    builds::{Plan, SeedPlan},
    image::Fetch,
    starts::decide,
    state::{Progress, SeedKey},
};
use crate::{Repositories, daemon::Daemon};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkPlace {
    /// On the host, as a launch or a CI job without `[shoal, docker]`.
    Host,
    JobContainers,
}

/// A consumer of a seed: the seed, the revision its worktree checks out,
/// such as a CI job's commit or a new workspace's base, none for the
/// default branch, and where the work runs.
pub(crate) type Consumer = (SeedKey, Option<String>, WorkPlace);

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

/// A named revision may move meanwhile, which no generation follows.
const DECISION_LIFETIME: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy)]
struct Decision {
    generation: u64,
    decided_at: Instant,
    awaits: bool,
}

/// A seed's generation moves whenever its snapshots or its pending build may
/// have changed.
#[derive(Debug, Default)]
pub(crate) struct SeedWaits {
    decided: HashMap<Consumer, Decision>,
    generations: HashMap<SeedKey, u64>,
    due: HashSet<Consumer>,
}

impl SeedWaits {
    /// Marks it due at `now` when that decision predates its seed's generation
    /// or outlived [`DECISION_LIFETIME`].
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

    /// Each consumer is decided again once looked up, and the consumers nobody
    /// looked up since the generation before are forgotten.
    pub(crate) fn forget(&mut self, seed: &SeedKey) {
        let generation = self.generations.entry(seed.clone()).or_default();
        *generation += 1;
        let current = *generation;
        self.decided
            .retain(|(of, _, _), decision| of != seed || decision.generation + 1 >= current);
    }

    pub(crate) fn take_due(&mut self) -> Vec<(Consumer, u64)> {
        let due = std::mem::take(&mut self.due);
        (due.into_iter())
            .map(|consumer| {
                let generation = self.generation(&consumer.0);
                (consumer, generation)
            })
            .collect()
    }

    /// Unless the generation moved on meanwhile. Returns whether that changes
    /// what a lookup answers, where an undecided consumer waits.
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

    fn generation(&self, seed: &SeedKey) -> u64 {
        self.generations.get(seed).copied().unwrap_or_default()
    }
}

/// The caches some work needs, which has waited `since` as of `now`.
pub struct Demands<'a> {
    pub caches: &'a [Demand],
    pub since: UnixTime,
    pub now: UnixTime,
}

impl Demands<'_> {
    /// Those whose patience has not ended.
    fn open(&self) -> impl Iterator<Item = AwaitedWarming> {
        (self.caches.iter()).filter_map(|demand| demand.awaited(self.since, self.now))
    }
}

/// What a consumer that needs `caches` asks of their warmings.
pub fn demands_of(caches: &[NeededCache]) -> Vec<Demand> {
    let demand = |needed: &NeededCache| Demand {
        cache: needed.name.clone(),
        limit: needed.patience.limit(),
    };
    caches.iter().map(demand).collect()
}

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
    /// The seed builds of `repository`, queued or running, that work at
    /// `revision` in `place` awaits as its `demands` allow. Nothing waits
    /// without such a build. A consumer not yet decided waits until [`run`]
    /// decides it, which this asks for.
    pub fn awaited_seed_builds(
        &self,
        repository: &RepositoryId,
        demands: &Demands<'_>,
        (revision, place): (Option<&str>, WorkPlace),
    ) -> Vec<AwaitedWarming> {
        (demands.open())
            .filter(|awaited| {
                let seed = SeedKey::new(repository, &awaited.cache);
                self.seeds.pending(&seed)
                    && self
                        .seeds
                        .lookup_wait((seed, revision.map(str::to_owned), place))
            })
            .collect()
    }

    /// The seed builds of `repository`, queued or running, that a warming
    /// awaits as its `demands` allow. It waits even where a snapshot has the
    /// build inputs, since it warms again once a cache it needs has.
    pub fn awaited_by_warming(
        &self,
        repository: &RepositoryId,
        demands: &Demands<'_>,
    ) -> Vec<AwaitedWarming> {
        (demands.open())
            .filter(|awaited| (self.seeds).pending(&SeedKey::new(repository, &awaited.cache)))
            .collect()
    }

    /// The seed builds the preparation of `space`'s worktree waits for, none
    /// while it waits for none.
    pub fn prepares_for_seed_build(&self, space: &SpaceId) -> Vec<AwaitedWarming> {
        self.seeds.preparing_for(space)
    }

    /// Such as once the user asks an agent to start at once.
    pub fn recheck_seed_waits(&self) {
        self.seeds.recheck_waits();
    }

    /// The worktree then starts without the seed. Its removal would otherwise
    /// wait for the build.
    pub fn stop_seed_wait(&self, space: &SpaceId) {
        self.seeds.stop_preparing(space);
    }

    /// Returns whether the worktree starts from the seeds: a failed check, an
    /// agent to start at once or a daemon about to exit starts it from the
    /// snapshots there are, and [`Self::stop_seed_wait`] without any warmed
    /// cache. It waits for every pending build its caches need together, so
    /// ranking promotes them all, and gives each up once the patience of its
    /// demand ends, counted from here.
    pub(super) async fn await_seed_builds(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        plans: &[(&Plan, Demand)],
    ) -> bool {
        let name = &workspace.name;
        let preparing = self.seeds.preparing(&workspace.id);
        let mut moves = self.seeds.moves();
        let since = UnixTime::now();
        loop {
            let open: Vec<_> = (plans.iter())
                .filter_map(|(plan, demand)| Some((*plan, demand.awaited(since, UnixTime::now())?)))
                .collect();
            let awaited = self.awaited_builds(daemon, repo, workspace, open).await;
            if awaited.is_empty() {
                return true;
            }
            let caches: Vec<&str> = awaited.iter().map(|awaited| &*awaited.cache).collect();
            let caches = caches.join(", ");
            // A cancelled preparation still leaves its checkout for a later setup.
            match daemon.spaces().creation_cancelled(&workspace.id) {
                Ok(true) => return true,
                Ok(false) => {}
                Err(error) => {
                    log!("the cancellation of {name} could not be checked: {error:#}");
                    return true;
                }
            }
            if daemon.queue().asked_at_once(&workspace.id) {
                log!("{name} starts at once, without waiting for the warming of {caches}");
                return true;
            }
            // The exit waits for this preparation and holds the warming back.
            if self.gates.exiting().is_some() {
                log!(
                    "{name} starts without waiting for the warming of {caches}, since the daemon is about to exit"
                );
                return true;
            }
            if preparing.waits_for() != awaited {
                log!("{name} waits for the warming of {caches} that brings its build inputs");
                preparing.wait(&awaited);
            }
            tokio::select! {
                moved = moves.changed() => {
                    if moved.is_err() {
                        return true;
                    }
                }
                () = self.gates.exit_begins() => {}
                () = patience_ends(&awaited) => {
                    log!("{name} runs out of patience for a warming of {caches}");
                }
                () = preparing.stopped() => {
                    log!("{name} stopped waiting for the warming of {caches} and starts without it");
                    return false;
                }
            }
        }
    }

    /// Those of `plans` whose pending build the worktree waits for, as their
    /// demands allow. A failed check waits for none.
    async fn awaited_builds(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        plans: Vec<(&Plan, AwaitedWarming)>,
    ) -> Vec<AwaitedWarming> {
        let mut awaits = Vec::new();
        for (plan, awaited) in plans {
            match (self.worktree_awaits(daemon, repo, plan, &workspace.path)).await {
                Ok(true) => awaits.push(awaited),
                Ok(false) => {}
                Err(error) => log!(
                    "{} starts without waiting for the warming of {}: {error:#}",
                    workspace.name,
                    awaited.cache
                ),
            }
        }
        awaits
    }

    /// Whether the pending build of `plan`'s seed brings `worktree` build
    /// inputs no snapshot has.
    async fn worktree_awaits(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        plan: &Plan,
        worktree: &Path,
    ) -> Result<bool> {
        if !self.seeds.pending(&SeedKey::new(&repo.id, &plan.cache)) {
            return Ok(false);
        }
        let layout = Layout::of(repo, &plan.cache);
        let seed = self.seed_plan(daemon, repo, &layout, Fetch::Local);
        let SeedPlan::Build(seed) = seed.await? else {
            return Ok(false);
        };
        let seed = *seed;
        let head = git::seed::head(worktree).await?;
        self.awaits_pending_build(repo, (&seed, plan), &head).await
    }

    /// Returns whether a decision changed.
    async fn decide_seed_waits(&self, daemon: &dyn Daemon) -> bool {
        let mut changed = false;
        for ((seed, revision, place), generation) in self.seeds.take_due_waits() {
            let wait = self.seed_wait(daemon, &seed, revision.as_deref(), place);
            let awaits = match wait.await {
                Ok(awaits) => awaits,
                Err(error) => {
                    let revision = revision.as_deref().unwrap_or("the default branch");
                    log!("could not tell whether {revision} waits for its seed: {error:#}");
                    false
                }
            };
            let consumer = (seed, revision, place);
            changed |= self.seeds.record_wait(consumer, generation, awaits);
        }
        changed
    }

    /// Work waits only for a build where it would start from the snapshot: on
    /// the host, or in an image for a job in its workspace's containers.
    async fn seed_wait(
        &self,
        daemon: &dyn Daemon,
        seed: &SeedKey,
        revision: Option<&str>,
        place: WorkPlace,
    ) -> Result<bool> {
        let repo = self.repository(&seed.repository).await?;
        let layout = Layout::of(&repo, &seed.cache);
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

    /// Never where the consumer's settings may not use what the seed builds.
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

    /// The running build's, or the default branch's tip for one that waits.
    async fn pending_commit(&self, repo: &Repository, plan: &Plan) -> Result<Option<CommitId>> {
        let seed = SeedKey::new(&repo.id, &plan.cache);
        Ok(match self.seeds.progress(&seed) {
            Some(Progress::Building { .. }) => self.seeds.building_commit(&seed),
            Some(Progress::Behind) => {
                Some(git::seed::branch_commit(&repo.path, &plan.branch).await?)
            }
            Some(Progress::Current | Progress::Failed) | None => None,
        })
    }

    /// Leaves out those whose commit the repository lost.
    async fn changes_from_snapshots(
        &self,
        repo: &Repository,
        plan: &Plan,
        target: &CommitId,
    ) -> Result<Vec<HashSet<String>>> {
        let snapshots = {
            let slot = self.seeds.slot(&SeedKey::new(&repo.id, &plan.cache));
            let _reading = slot.read_snapshot().await;
            self.snapshots(&Layout::of(repo, &plan.cache)).await?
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

/// Resolves when the first patience among `awaited` ends, never where none has
/// a limit.
async fn patience_ends(awaited: &[AwaitedWarming]) {
    match warmth::next_expiry(awaited) {
        Some(at) => tokio::time::sleep(at.duration_since(UnixTime::now())).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests;
