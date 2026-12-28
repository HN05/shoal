//! A seed failure never fails the operation that met it: a workspace without
//! a seed still builds, only from scratch.
use std::{
    collections::{BTreeMap, HashMap, hash_map},
    sync::Arc,
    time::Duration,
};

use anyhow::{Result, bail, ensure};
use shoal_core::{
    config::{
        Effective,
        repo::{NeededCache, Warming},
    },
    fsutil::off_runtime,
};
use shoal_daemon_base::{
    alerts::NewAlert,
    conditions::{self, Condition, Ongoing},
    log,
    notifications::{About, AlertKind},
    run_usage::RunUsage,
};
use shoal_git::{
    self as git,
    default_branch::{self, DefaultBranchLookup},
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::Repository;
use shoal_protocol::time::UnixTime;
use shoal_refs::{BranchName, CommitId};
use shoal_schedule::warmth::Demand;
use tokio::task::JoinHandle;

use self::decide::Refresh;
use super::{
    Layout, SeedDir, Snapshot, Staged,
    build::{self, Build, Previous, Settings, Toolchains},
    container::{MachineAlerts, StepContainer},
    deliveries::clear_outputs,
    image::{Fetch, SeedImage, SeedPlace},
    kept,
    starts::decide as decide_start,
    state::{Build as SeedBuild, SeedKey, SeedSlot},
    steps::{BuildMemory, Built, SeedStopped, StepFailure, StepIdentity, run_build},
    waits::{WorkPlace, demands_of},
    worktree::check_out_seed,
};
use crate::{
    Repositories,
    daemon::{Daemon, SeedAdmission, SeedJobs, SeedRequest},
};

mod decide;

const REFRESH_INTERVAL: Duration = Duration::from_secs(60);

pub(super) enum SeedPlan {
    Build(Box<Plan>),
    NoSeed,
    Unavailable,
}

pub(super) struct Plan {
    /// The cache it warms.
    pub(super) cache: String,
    pub(super) branch: BranchName,
    pub(super) settings: Settings,
    caches: BTreeMap<String, shoal_core::config::repo::Cache>,
    /// The exclusive caches the build holds.
    exclusive: Vec<String>,
    pub(super) image: Option<SeedImage>,
}

impl Plan {
    /// Whether each worktree keeps outputs of its own.
    pub(super) fn is_copy(&self) -> bool {
        (self.caches.get(&self.cache)).is_some_and(shoal_core::config::repo::Cache::is_copy)
    }

    /// A snapshot built in an image suits only a job in its workspace's
    /// containers.
    pub(super) fn place(&self) -> WorkPlace {
        match self.image {
            Some(_) => WorkPlace::JobContainers,
            None => WorkPlace::Host,
        }
    }

    /// A build in an image's container runs without the jobserver, whose
    /// descriptor no process the runtime starts inherits.
    pub(super) fn jobs(&self) -> SeedJobs {
        match self.image {
            Some(_) => SeedJobs::Unbounded,
            None => SeedJobs::Granted,
        }
    }

    /// None unless `settings` warm the cache of `layout`.
    pub(super) async fn new(
        repo: &Repository,
        layout: &Layout,
        settings: &Effective,
        image: Option<SeedImage>,
    ) -> Result<Option<Self>> {
        let Some((name, cache, warming)) = (layout.cache())
            .and_then(|name| warmed_caches(settings).find(|(warmed, ..)| *warmed == name))
        else {
            return Ok(None);
        };
        let branch = default_branch::resolve(&repo.path, DefaultBranchLookup::Cached).await?;
        let presets = settings.setup.presets.as_deref().unwrap_or_default();
        let mut values = settings.env.clone();
        if image.is_some() {
            values.extend(shoal_core::presets::container_environment(
                presets,
                &settings.env,
            ));
        }
        // Builds see the workspaces' [env], so their outputs stay reusable.
        let caches = shoal_core::caches::Layout::of(repo);
        let exclusive = settings.warming_exclusive(name);
        let directories = caches
            .locate(&settings.caches, Some(&layout.private()))
            .with(caches.held(&exclusive));
        let environment = shoal_core::env::render_seed_environment(
            &values,
            &layout.worktree(),
            branch.as_str(),
            repo.display_name(),
            &directories,
        );
        Ok(Some(Self {
            cache: name.to_owned(),
            settings: Settings {
                build: Build::of(warming),
                outputs: build::outputs(cache),
                tracks_env: build::tracks_env(cache),
                environment,
                image: image.as_ref().map(|image| image.id.clone()),
            },
            caches: settings.caches.clone(),
            exclusive,
            branch,
            image,
        }))
    }
}

/// What a build asks of the queue before it is admitted.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asks {
    jobs: SeedJobs,
    exclusive: Vec<String>,
}

impl Asks {
    fn of(plan: &Plan) -> Self {
        Self {
            jobs: plan.jobs(),
            exclusive: plan.exclusive.clone(),
        }
    }
}

/// A warming must release its admission before it waits for an input.
/// Only errors from an actual build count against the commit.
pub(super) enum Interrupted {
    Git,
    Snapshot(Arc<SeedSlot>),
    ChangedRequest,
    Error(anyhow::Error),
}

impl From<anyhow::Error> for Interrupted {
    fn from(error: anyhow::Error) -> Self {
        Self::Error(error)
    }
}

pub(super) type Attempt<T> = Result<T, Interrupted>;

/// The caches that warming fills, by name.
pub(super) fn warmed_caches(
    settings: &Effective,
) -> impl Iterator<Item = (&str, &shoal_core::config::repo::Cache, Warming<'_>)> {
    settings.warmed_caches()
}

/// Each seed refreshes on a task of its own, so a build that waits for its
/// admission or fails never delays another seed's, and each repository's
/// seeds are listed on a task of their own.
pub async fn run(repositories: Arc<Repositories>, daemon: Arc<dyn Daemon>) {
    repositories.purge_resets().await;
    let refreshes = Refreshes::default();
    let _aborts = AbortOnDrop(refreshes.clone());
    loop {
        for repo in repositories.list() {
            let key = Refreshing::Repository(repo.id.clone());
            let (repositories, daemon, seeds) =
                (repositories.clone(), daemon.clone(), refreshes.clone());
            refreshes.start(key, async move {
                let caches = repositories.refresh_repository(&*daemon, &repo).await;
                for cache in caches {
                    let key = Refreshing::Seed(SeedKey::new(&repo.id, &cache));
                    let (repositories, daemon, repo) =
                        (repositories.clone(), daemon.clone(), repo.clone());
                    seeds.start(key, async move {
                        let refreshing = repositories.refresh_one(&*daemon, &repo, &cache);
                        repositories
                            .slow_record
                            .pass("seed build", refreshing)
                            .await;
                    });
                }
            });
        }
        tokio::time::sleep(REFRESH_INTERVAL).await;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Refreshing {
    Repository(RepositoryId),
    Seed(SeedKey),
}

#[derive(Default, Clone)]
struct Refreshes(Arc<std::sync::Mutex<HashMap<Refreshing, JoinHandle<()>>>>);

impl Refreshes {
    /// Unless one runs already.
    fn start(&self, key: Refreshing, refresh: impl Future<Output = ()> + Send + 'static) {
        let mut running = self.0.lock().expect("seed refreshes lock");
        running.retain(|_, running| !running.is_finished());
        if let hash_map::Entry::Vacant(vacant) = running.entry(key) {
            vacant.insert(tokio::spawn(refresh));
        }
    }
}

/// Dropping it aborts them, as the daemon's end drops the task that
/// refreshes.
struct AbortOnDrop(Refreshes);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        let running = self.0.0.lock().expect("seed refreshes lock");
        for running in running.values() {
            running.abort();
        }
    }
}

/// Refill spares apart from builds, which can run for minutes: when a
/// workspace took one or a build froze a snapshot, and every
/// [`REFRESH_INTERVAL`] after a failure or a daemon restart.
pub async fn run_spares(repositories: Arc<Repositories>, daemon: Arc<dyn Daemon>) {
    loop {
        repositories
            .slow_record
            .pass("seed spares", repositories.refill_spares(&*daemon))
            .await;
        tokio::select! {
            _ = tokio::time::sleep(REFRESH_INTERVAL) => {}
            _ = repositories.seeds.spare_wanted() => {}
        }
    }
}

impl Repositories {
    pub async fn refresh_seeds(&self, daemon: &dyn Daemon) {
        let repositories = self.list();
        let refreshes = (repositories.iter()).map(|repo| async move {
            let caches = self.refresh_repository(daemon, repo).await;
            let seeds = (caches.iter()).map(|cache| self.refresh_one(daemon, repo, cache));
            futures_util::future::join_all(seeds).await;
        });
        futures_util::future::join_all(refreshes).await;
    }

    /// The caches whose seeds refresh: every one that warms. The seeds of
    /// other caches, and the one seed of releases that warmed no named cache,
    /// go.
    async fn refresh_repository(&self, daemon: &dyn Daemon, repo: &Repository) -> Vec<String> {
        self.end_left_warmings(daemon, repo).await;
        let caches = match self.repository_settings(&repo.id).await {
            Ok(settings) => (warmed_caches(&settings))
                .map(|(name, ..)| name.to_owned())
                .collect::<Vec<_>>(),
            Err(error) => {
                log!("seeds of {}: {error:#}", repo.display_name());
                return Vec::new();
            }
        };
        let discarded = match self.discard_seeds(daemon, repo, &caches).await {
            Ok(()) => {
                let subject = repo.id.to_string();
                conditions::end_others(&self.store, Condition::SeedUnremoved, &subject, &[]).await
            }
            discarded => discarded,
        };
        if let Err(error) = discarded {
            let name = repo.display_name();
            let message = format!("Removing the unused seeds of {name} failed: {error:#}");
            let subject = repo.id.to_string();
            let unremoved = Ongoing::of(
                Condition::SeedUnremoved,
                &subject,
                format_args!("{error:#}"),
            );
            self.alert_while(daemon, unremoved, message).await;
        }
        caches
    }

    /// Release the exclusive caches of the warmings an earlier daemon ran,
    /// whether or not their caches still warm, once their containers are gone.
    async fn end_left_warmings(&self, daemon: &dyn Daemon, repo: &Repository) {
        for cache in daemon.queue().left_warmings(&repo.id) {
            let layout = Layout::of(repo, &cache);
            if self.seeds.first_refresh(&SeedKey::new(&repo.id, &cache)) {
                self.remove_earlier_daemons_container(daemon, repo, &layout)
                    .await;
            }
            daemon.queue().end_left_warmings(&repo.id, &cache);
        }
    }

    pub(super) async fn refresh_one(&self, daemon: &dyn Daemon, repo: &Repository, cache: &str) {
        if let Err(error) = self.refresh_seed(daemon, repo, cache).await {
            let name = repo.display_name();
            let message = format!("Warming {cache} for {name} failed: {error:#}");
            let stale = stale_seed(repo, cache, format_args!("{error:#}"));
            self.alert_while(daemon, stale, message).await;
        }
    }

    async fn refresh_seed(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        cache: &str,
    ) -> Result<()> {
        let layout = Layout::of(repo, cache);
        let key = SeedKey::new(&repo.id, cache);
        if self.seeds.first_refresh(&key) {
            self.remove_earlier_daemons_container(daemon, repo, &layout)
                .await;
        }
        let plan = match (self.seed_plan(daemon, repo, &layout, Fetch::Refresh)).await? {
            SeedPlan::Build(plan) => *plan,
            // The next listing of the repository's seeds discards it.
            SeedPlan::NoSeed => return Ok(()),
            SeedPlan::Unavailable => {
                // Building on the host meanwhile would cost a full rebuild
                // there and another once the image is back.
                log!(
                    "seed of {cache} of {}: its image is unavailable here; the seed keeps its \
                     snapshot",
                    repo.display_name()
                );
                return Ok(());
            }
        };
        let slot = self.seed_slot(repo, &layout);
        let _build = slot.lock_build().await;
        if self.repository(&repo.id).await.is_err() {
            return Ok(());
        }
        self.remove_seed_container(daemon, repo, &layout).await;
        let mut plan = plan;
        loop {
            let attempt = self.warm(daemon, repo, &layout, &plan, (&key, &slot)).await;
            match attempt {
                Ok(()) => return Ok(()),
                Err(Interrupted::Error(error)) => return Err(error),
                Err(Interrupted::Git) => drop(self.gates.lock_git(&repo.id).await),
                Err(Interrupted::Snapshot(input)) => drop(input.read_snapshot().await),
                Err(Interrupted::ChangedRequest) => {}
            }
            let SeedPlan::Build(current) =
                self.seed_plan(daemon, repo, &layout, Fetch::Local).await?
            else {
                return Ok(());
            };
            plan = *current;
        }
    }

    /// Runs under the seed's build lock, before a refresh plans or waits for
    /// a build, either of which a registry or memory pressure may hold up.
    /// Within one daemon's run, every build removes its containers before it
    /// ends.
    async fn remove_earlier_daemons_container(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        layout: &Layout,
    ) {
        let slot = self.seed_slot(repo, layout);
        let _build = slot.lock_build().await;
        self.remove_seed_container(daemon, repo, layout).await;
    }

    pub(super) fn seed_slot(&self, repo: &Repository, layout: &Layout) -> Arc<SeedSlot> {
        let cache = layout.cache().unwrap_or_default();
        self.seeds.slot(&SeedKey::new(&repo.id, cache))
    }

    /// `None` when the snapshot holds it or it last failed.
    async fn wanted_build(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        layout: &Layout,
        plan: &Plan,
    ) -> Attempt<Option<SeedBuild>> {
        let tip = git::seed::branch_commit(&repo.path, &plan.branch).await?;
        let needed = self.needed_seeds(daemon, repo, &plan.cache).await?;
        let wanted = SeedBuild {
            commit: tip,
            settings: plan.settings.clone(),
            needed: self.needed_builds(repo, &needed)?,
        };
        let installed = Snapshot::open(layout)?.map(|snapshot| snapshot.build());
        let key = SeedKey::new(&repo.id, &plan.cache);
        let failed = self.seeds.failure(&key);
        let refresh = decide::refresh(&wanted, installed.as_ref(), failed.as_ref());
        if !refresh.keeps_failure() {
            self.seeds.record_result(&key, None);
        }
        self.seeds.record_progress(&key, Some(refresh.progress()));
        Ok((refresh == Refresh::Build).then_some(wanted))
    }

    /// One admission covers every commit that arrived while queued. Only
    /// the build slot survives an interrupted attempt.
    async fn warm(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        layout: &Layout,
        plan: &Plan,
        (key, slot): (&SeedKey, &SeedSlot),
    ) -> Attempt<()> {
        let Some(queued) = self.wanted_build(daemon, repo, layout, plan).await? else {
            return Ok(());
        };
        let needed = self.needed_by_warming(&repo.id, &key.cache).await?;
        self.expect_builds(daemon, repo, &needed).await?;
        let asks = Asks::of(plan);
        let asked = (key, asks.clone(), demands_of(&needed));
        let admission = match self.admitted_build(daemon, asked, slot).await {
            Ok(admission) => admission,
            Err(error) => {
                self.record_build(daemon, (repo, key), queued, Err(error))
                    .await?;
                return Ok(());
            }
        };
        let SeedPlan::Build(plan) = self.seed_plan(daemon, repo, layout, Fetch::Local).await?
        else {
            return Ok(());
        };
        if Asks::of(&plan) != asks {
            return Err(Interrupted::ChangedRequest);
        }
        let Some(mut build) = self.wanted_build(daemon, repo, layout, &plan).await? else {
            return Ok(());
        };
        let attempt = self
            .build_seed(daemon, repo, layout, (&plan, &mut build), (slot, admission))
            .await;
        let result = match attempt {
            Ok(failures) => Ok(failures),
            Err(Interrupted::Error(error)) => Err(error),
            Err(busy) => return Err(busy),
        };
        self.record_build(daemon, (repo, key), build, result)
            .await?;
        Ok(())
    }

    /// The caches the warming of `cache` needs, as the default branch's
    /// settings say.
    async fn needed_by_warming(
        &self,
        repository: &RepositoryId,
        cache: &str,
    ) -> Result<Vec<NeededCache>> {
        let settings = self.repository_settings(repository).await?;
        Ok(settings.warming_caches(cache))
    }

    /// Record which of `needed` are about to warm. Their own refreshes, which
    /// run beside this one, may not have told yet, and the queue lets work go
    /// on past a warming it knows nothing of.
    async fn expect_builds(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        needed: &[NeededCache],
    ) -> Attempt<()> {
        for NeededCache { name, .. } in needed {
            if self.seeds.pending(&SeedKey::new(&repo.id, name)) {
                continue;
            }
            let layout = Layout::of(repo, name);
            let expecting = async {
                let plan = self.seed_plan(daemon, repo, &layout, Fetch::Local).await?;
                if let SeedPlan::Build(plan) = plan {
                    self.wanted_build(daemon, repo, &layout, &plan).await?;
                }
                Ok(())
            };
            match expecting.await {
                Ok(()) => {}
                // Its own refresh reports what fails.
                Err(Interrupted::Error(error)) => {
                    log!("could not tell whether {name} is about to warm: {error:#}");
                }
                Err(busy) => return Err(busy),
            }
        }
        Ok(())
    }

    /// The seeds of the caches the warming of `cache` needs, as they warm now.
    async fn needed_seeds(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        cache: &str,
    ) -> Result<Vec<(Layout, Plan)>> {
        let mut needed = Vec::new();
        for NeededCache { name, .. } in self.needed_by_warming(&repo.id, cache).await? {
            let layout = Layout::of(repo, &name);
            let plan = self.seed_plan(daemon, repo, &layout, Fetch::Local).await?;
            if let SeedPlan::Build(plan) = plan {
                needed.push((layout, *plan));
            }
        }
        Ok(needed)
    }

    /// A build protection stopped builds again once it fits. A failed build is
    /// not retried until the branch or the settings change or the daemon
    /// restarts; one whose soft steps alone failed built a current snapshot.
    async fn record_build(
        &self,
        daemon: &dyn Daemon,
        (repo, key): (&Repository, &SeedKey),
        build: SeedBuild,
        result: Result<Vec<StepFailure>>,
    ) -> Result<()> {
        let stopped = matches!(&result, Err(error) if error.is::<SeedStopped>());
        let progress = decide::built(stopped, result.is_err());
        self.seeds.record_progress(key, Some(progress));
        self.seeds.record_stop(key, stopped);
        if stopped {
            return Ok(());
        }
        self.seeds
            .record_result(key, result.is_err().then_some(build));
        self.report_soft_failures(daemon, repo, &key.cache, &result?)
            .await
    }

    /// Follow a build that published a snapshot without the outputs of the
    /// steps in `failures`: whatever else kept the seed stale has ended.
    async fn report_soft_failures(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        cache: &str,
        failures: &[StepFailure],
    ) -> Result<()> {
        let stale: Vec<Ongoing> = (failures.iter())
            .map(|failure| stale_seed(repo, cache, failure))
            .collect();
        let subject = seed_subject(repo, cache);
        conditions::end_others(&self.store, Condition::SeedStale, &subject, &stale).await?;
        let name = repo.display_name();
        for (failure, stale) in failures.iter().zip(stale) {
            let message = format!(
                "Warming {cache} for {name} kept the outputs of its other steps: {failure}; \
                 new workspaces start without its outputs"
            );
            self.alert_while(daemon, stale, message).await;
        }
        Ok(())
    }

    pub(super) async fn seed_plan(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        layout: &Layout,
        fetch: Fetch,
    ) -> Result<SeedPlan> {
        let settings = self.repository_settings(&repo.id).await?;
        let image = match (self.seed_image(daemon, &repo.id, &settings, fetch)).await? {
            SeedPlace::Host => None,
            SeedPlace::Image(image) => Some(image),
            SeedPlace::Unavailable => return Ok(SeedPlan::Unavailable),
        };
        Ok(match Plan::new(repo, layout, &settings, image).await? {
            Some(plan) => SeedPlan::Build(Box::new(plan)),
            None => SeedPlan::NoSeed,
        })
    }

    /// Removes the seeds of caches other than `caches`, and the whole seed
    /// directory once no cache is warmed.
    async fn discard_seeds(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        caches: &[String],
    ) -> Result<()> {
        let seeds = SeedDir::of(repo);
        if !seeds.root().exists() {
            return Ok(());
        }
        if caches.is_empty() {
            let _seed = self.stop_seed_build(&repo.id).await;
            let _git = self.gates.lock_git(&repo.id).await;
            self.ensure_available(&repo.id).await?;
            return self.remove_seed(daemon, repo).await;
        }
        let dir = seeds.clone();
        let layouts = off_runtime::run(move || dir.layouts()).await?;
        for layout in layouts {
            if layout
                .cache()
                .is_some_and(|cache| caches.iter().any(|kept| kept == cache))
            {
                continue;
            }
            let slot = self.seed_slot(repo, &layout);
            let _seed = slot.stop().await;
            let _git = self.gates.lock_git(&repo.id).await;
            self.ensure_available(&repo.id).await?;
            self.remove_seed_layout(daemon, repo, &layout).await?;
            if let Some(cache) = layout.cache() {
                let key = SeedKey::new(&repo.id, cache);
                self.seeds.record_result(&key, None);
                self.seeds.record_progress(&key, None);
            }
        }
        Ok(())
    }

    pub(super) async fn try_seed_checkout(
        &self,
        repo: &Repository,
        layout: &Layout,
        tip: &CommitId,
    ) -> Attempt<()> {
        let _git = self.gates.try_lock_git(&repo.id).ok_or(Interrupted::Git)?;
        self.ensure_available(&repo.id).await?;
        check_out_seed(repo, layout, tip).await?;
        Ok(())
    }

    async fn prepare_seed(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        layout: &Layout,
        plan: &Plan,
        build: &mut SeedBuild,
    ) -> Attempt<Option<Previous>> {
        let tip = &build.commit;
        let needed = self.needed_seeds(daemon, repo, &plan.cache).await?;
        let from_copies = needed.iter().any(|(_, needed)| needed.is_copy());
        self.try_seed_checkout(repo, layout, tip).await?;
        if from_copies {
            clear_outputs(layout, plan, &needed).await?;
        }
        build.needed = self.take_needed(repo, layout, (plan, tip), &needed).await?;
        if from_copies {
            Ok(None)
        } else {
            Ok(previous_build(layout, tip).await?)
        }
    }

    /// Returns how its soft steps failed. The caller holds `slot`'s gate.
    /// Repository removal cancels the build and waits for it to return, and
    /// protection's stop fails it with [`SeedStopped`]. A build in an image runs
    /// its steps in a container through `daemon`'s runtime.
    async fn build_seed(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        layout: &Layout,
        (plan, build): (&Plan, &mut SeedBuild),
        (slot, admission): (&SeedSlot, Box<dyn SeedAdmission + '_>),
    ) -> Attempt<Vec<StepFailure>> {
        let previous = self.prepare_seed(daemon, repo, layout, plan, build).await?;
        let tip = &build.commit;
        let key = SeedKey::new(&repo.id, &plan.cache);
        let _building = self
            .seeds
            .start_building(&key, (UnixTime::now(), tip.clone()));
        // Under the build lock, which keeps cache emptying out until the
        // build ends.
        let caches = shoal_core::caches::directories_in(
            repo,
            &plan.caches,
            &layout.private(),
            &plan.exclusive,
        )?;
        match &plan.image {
            Some(image) => log!(
                "warming {} for {} at {tip} in {}",
                plan.cache,
                repo.path.display(),
                image.name
            ),
            None => log!(
                "warming {} for {} at {tip}",
                plan.cache,
                repo.path.display()
            ),
        }
        let identity = StepIdentity::prepare(&self.paths, &*admission, &layout.worktree()).await?;
        let alerts = self.machine_alerts(daemon);
        let container = match &plan.image {
            Some(image) => {
                let mounts = caches.into_values();
                let containers = (daemon.containers(), &self.seeds, &alerts as _);
                let seed = (&repo.id, layout);
                Some(StepContainer::prepare(image, seed, mounts, containers).await?)
            }
            None => None,
        };
        let built = measured_build(
            (plan, self.config.inherited()),
            previous.as_ref(),
            layout,
            (slot, &identity, container.as_ref()),
            &*admission,
        )
        .await?;
        // Only the build slot protects publication. No step can start or
        // still write the caches once measured_build returns.
        drop(admission);
        self.freeze_seed(repo, layout, plan, build, built.toolchains)
            .await?;
        // The new snapshot needs its own spare.
        self.seeds.want_spare();
        Ok(built.soft_failures)
    }

    /// Waits for healthy readings too when protection stopped the last build.
    /// Removal's cancel of the build `slot` ends the wait, and
    /// `shoal queue cancel` ends it as protection's stop does.
    async fn admitted_build<'a>(
        &self,
        daemon: &'a dyn Daemon,
        (seed, asks, demands): (&'a SeedKey, Asks, Vec<Demand>),
        slot: &SeedSlot,
    ) -> Result<Box<dyn SeedAdmission + 'a>> {
        let after_stop = self.seeds.stopped_last(seed);
        let mut admission = daemon
            .queue()
            .admit_seed_build(SeedRequest {
                repository: &seed.repository,
                cache: &seed.cache,
                jobs: asks.jobs,
                after_stop,
                demands,
                exclusive: asks.exclusive,
            })
            .await?;
        let (mut cancel, mut stopped) = (slot.cancelled(), admission.stopped());
        tokio::select! {
            () = admission.admitted() => Ok(admission),
            _ = cancel.wait_for(|cancelled| *cancelled) => bail!("seed build cancelled"),
            _ = stopped.wait_for(|stopped| *stopped) => Err(SeedStopped.into()),
        }
    }

    /// Clones of the current snapshot go on meanwhile, and the replaced one is
    /// deleted once nothing reads it. The caller holds the build slot, which
    /// keeps every other change to the snapshots out.
    async fn freeze_seed(
        &self,
        repo: &Repository,
        layout: &Layout,
        plan: &Plan,
        build: &SeedBuild,
        toolchains: Toolchains,
    ) -> Result<()> {
        let staged = Snapshot::stage(layout, &plan.settings.outputs).await?;
        self.install_snapshot(repo, layout, staged, build, toolchains)
            .await?;
        let retired = layout.clone();
        off_runtime::run(move || retired.remove_retired()).await
    }

    /// Checked under the Git gate while the repository is available, once the
    /// clones of the current snapshot end.
    async fn install_snapshot(
        &self,
        repo: &Repository,
        layout: &Layout,
        staged: Staged,
        build: &SeedBuild,
        toolchains: Toolchains,
    ) -> Result<()> {
        let tip = &build.commit;
        let slot = self.seed_slot(repo, layout);
        let _snapshot = slot.write_snapshot().await;
        let _git = self.gates.lock_git(&repo.id).await;
        self.ensure_available(&repo.id).await?;
        let worktree = layout.worktree();
        ensure!(
            git::seed::head(&worktree).await? == *tip,
            "the seed worktree moved during its build"
        );
        let files = git::seed::tracked_files(&worktree).await?;
        let snapshots = self.snapshots(layout).await?;
        let keep = kept::retained_beside(&worktree, snapshots, tip, &build.settings.build).await?;
        let built = (build.clone(), toolchains);
        let layout = layout.clone();
        off_runtime::run(move || staged.install(&layout, built, files, &keep)).await
    }

    pub async fn refill_spares(&self, daemon: &dyn Daemon) {
        for repo in self.list() {
            let seeds = SeedDir::of(&repo);
            for cache in off_runtime::run(move || seeds.caches())
                .await
                .unwrap_or_default()
            {
                let seed = SeedKey::new(&repo.id, &cache);
                if let Err(error) = self.refill_spare(daemon, &seed).await {
                    let name = repo.display_name();
                    log!("seed spare of {cache} for {name}: {error:#}");
                }
            }
        }
    }

    /// Only when a new workspace under its settings would start from the
    /// snapshot and the host has headroom for it. Starts clone and take the spare
    /// meanwhile.
    async fn refill_spare(&self, daemon: &dyn Daemon, seed: &SeedKey) -> Result<()> {
        let slot = self.seeds.slot(seed);
        let _snapshot = slot.read_snapshot().await;
        // Read under the lock: a move or removal of the repository holds it.
        let Ok(repo) = self.repository(&seed.repository).await else {
            return Ok(());
        };
        let layout = Layout::of(&repo, &seed.cache);
        let Some(snapshot) = Snapshot::open(&layout)? else {
            return Ok(());
        };
        // A start meanwhile clones, as it would without spares.
        if layout.has_spare() || !self.seed_headroom(daemon, &layout) {
            return Ok(());
        }
        let SeedPlan::Build(plan) = (self.seed_plan(daemon, &repo, &layout, Fetch::Local)).await?
        else {
            return Ok(());
        };
        let plan = *plan;
        if decide_start::differences(&plan.settings, &snapshot.settings).is_empty() {
            snapshot.refill_spare(&layout).await?;
        }
        Ok(())
    }

    /// A spare takes no admission in the agent queue, unlike a build.
    fn seed_headroom(&self, daemon: &dyn Daemon, layout: &Layout) -> bool {
        daemon
            .host()
            .clear_of_overload(&[self.paths.state.as_path(), layout.root()])
    }

    pub(super) fn machine_alerts<'a>(&'a self, daemon: &'a dyn Daemon) -> MachineAlerts<'a> {
        MachineAlerts {
            notifications: &self.notifications,
            coordinators: daemon.coordinators(),
        }
    }

    /// Tell this machine's owner and agents of `message`, once each while the
    /// trouble with a seed is `ongoing`.
    async fn alert_while(&self, daemon: &dyn Daemon, ongoing: Ongoing, message: String) {
        let alert = NewAlert::shoal(AlertKind::SeedFailed, About::named(None), message);
        (self.notifications)
            .notify(daemon.coordinators(), alert.while_ongoing(ongoing))
            .await;
    }

    pub(super) async fn alert_seed_failed(
        &self,
        daemon: &dyn Daemon,
        about: About,
        message: String,
    ) {
        let alert = NewAlert::shoal(AlertKind::SeedFailed, about, message);
        self.notifications
            .notify(daemon.coordinators(), alert)
            .await;
    }
}

fn seed_subject(repo: &Repository, cache: &str) -> String {
    format!("{}/{cache}", repo.id)
}

fn stale_seed(repo: &Repository, cache: &str, cause: impl std::fmt::Display) -> Ongoing {
    Ongoing::of(Condition::SeedStale, &seed_subject(repo, cache), cause)
}

/// Run the build `plan` describes in `layout`'s worktree, after `previous`,
/// until `slot`'s cancel, its steps acting as `identity` says, in
/// `container` for a build in an image, and keep what it used for the next
/// build's estimate through `admission`: cut short when it was cancelled or
/// protection stopped it. The daemon, which inherited `inherited`, runs it.
async fn measured_build(
    (plan, inherited): (&Plan, &shoal_core::env::Environment),
    previous: Option<&Previous>,
    layout: &Layout,
    (slot, identity, container): (&SeedSlot, &StepIdentity<'_>, Option<&StepContainer<'_>>),
    admission: &dyn SeedAdmission,
) -> Result<Built> {
    let memory = match container {
        Some(_) => BuildMemory::without_jobserver(admission),
        None => BuildMemory::new(admission)?,
    };
    let started = std::time::Instant::now();
    let paths = (&*layout.worktree(), &*layout.log());
    let built = run_build(
        (plan, inherited),
        previous,
        paths,
        (slot.cancelled(), identity),
        (&memory, container),
    )
    .await;
    let cut_short =
        memory.cut_short() || *admission.stopped().borrow() || *slot.cancelled().borrow();
    let run = RunUsage {
        ended_at: UnixTime::now(),
        peak_memory: memory.peak(),
        duration: started.elapsed(),
        whole: !cut_short,
        oom_killed: memory.oom_killed(),
        // The admission keeps these, and its `ran` fills them in.
        estimate: None,
        pauses: Vec::new(),
        stop: None,
        shortfall: None,
        request: None,
        curve: memory.curve(),
        after_stop: false,
        failed: !cut_short && built.is_err(),
        lesson: None,
        arguments: None,
    };
    admission.ran(run).await;
    built
}

/// The caller holds the build slot, which keeps the snapshot from changing.
async fn previous_build(layout: &Layout, tip: &CommitId) -> Result<Option<Previous>> {
    let Some(snapshot) = Snapshot::open(layout)? else {
        return Ok(None);
    };
    let worktree = layout.worktree();
    let commit = snapshot.commit.as_str();
    let changed = if git::has_commit(&worktree, commit).await? {
        Some(git::seed::changed_between(&worktree, commit, tip.as_str()).await?)
    } else {
        None
    };
    Ok(Some(Previous {
        settings: snapshot.settings,
        toolchains: snapshot.toolchains,
        changed,
    }))
}

#[cfg(test)]
mod tests;
