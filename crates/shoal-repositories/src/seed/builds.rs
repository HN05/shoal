//! Keeping each repository's seed at its default branch's tip. A seed
//! failure never fails the operation that met it: a workspace without a
//! seed still builds, only from scratch.
use std::{
    collections::{BTreeMap, HashMap, hash_map},
    sync::Arc,
    time::Duration,
};

use anyhow::{Result, bail, ensure};
use shoal_core::{config::Effective, fsutil::off_runtime};
use shoal_daemon_base::{
    alerts::NewAlert,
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
use tokio::task::JoinHandle;

use self::decide::Refresh;
use super::{
    Layout, Snapshot, Staged,
    build::{self, Build, Previous, Settings, Toolchains},
    container::StepContainer,
    image::{Fetch, SeedImage, SeedPlace},
    kept,
    starts::decide as decide_start,
    state::{Build as SeedBuild, SeedSlot},
    steps::{BuildMemory, Built, SeedStopped, StepFailure, StepIdentity, run_build},
    waits::WorkPlace,
    worktree::check_out_seed,
};
use crate::{
    Repositories,
    daemon::{Daemon, SeedAdmission, SeedJobs},
};

mod decide;

/// How often the daemon looks for a default branch that moved.
const REFRESH_INTERVAL: Duration = Duration::from_secs(60);

/// What a repository's seed settings call for on this machine.
pub(super) enum SeedPlan {
    Build(Box<Plan>),
    NoSeed,
    /// The seed builds in an image whose ID is unknown now.
    Unavailable,
}

/// What one repository's seed builds, from its resolved `[setup.seed]` table.
pub(super) struct Plan {
    pub(super) branch: BranchName,
    pub(super) settings: Settings,
    caches: BTreeMap<String, shoal_core::config::repo::Cache>,
    /// The image the build runs in, none for a build on the host.
    pub(super) image: Option<SeedImage>,
}

impl Plan {
    /// Where work would start from the seed's snapshots: a snapshot built
    /// in an image suits only a job in its workspace's containers.
    pub(super) fn place(&self) -> WorkPlace {
        match self.image {
            Some(_) => WorkPlace::JobContainers,
            None => WorkPlace::Host,
        }
    }

    /// How many jobs the build's steps run at once: a build in an image's
    /// container runs without the jobserver, whose descriptor no process the
    /// runtime starts inherits.
    pub(super) fn jobs(&self) -> SeedJobs {
        match self.image {
            Some(_) => SeedJobs::Unbounded,
            None => SeedJobs::Granted,
        }
    }

    /// The seed `settings` describe, built in `image` or on the host, or
    /// `None` when they configure none.
    pub(super) async fn new(
        repo: &Repository,
        layout: &Layout,
        settings: &Effective,
        image: Option<SeedImage>,
    ) -> Result<Option<Self>> {
        let seed = &settings.setup.seed;
        let presets = settings.setup.presets.as_deref().unwrap_or_default();
        let Some(build) = Build::of(seed, presets, &layout.worktree()) else {
            return Ok(None);
        };
        let branch = default_branch::resolve(&repo.path, DefaultBranchLookup::Cached).await?;
        let mut values = settings.env.clone();
        if image.is_some() {
            values.extend(shoal_core::presets::container_environment(
                presets,
                &settings.env,
            ));
        }
        // Builds see the workspaces' [env], so their outputs stay reusable.
        let environment = shoal_core::env::render_seed_environment(
            &values,
            &layout.worktree(),
            branch.as_str(),
            repo.display_name(),
            &shoal_core::caches::locate(repo, &settings.caches),
        );
        Ok(Some(Self {
            settings: Settings {
                build,
                paths: build::outputs(seed, presets),
                tracks_env: build::tracks_env(seed, presets),
                environment,
                image: image.as_ref().map(|image| image.id.clone()),
            },
            caches: settings.caches.clone(),
            branch,
            image,
        }))
    }
}

/// Refresh each repository's seed every [`REFRESH_INTERVAL`], on a task of
/// its own, so a build that waits for its admission or fails never delays
/// another repository's.
pub async fn run(repositories: Arc<Repositories>, daemon: Arc<dyn Daemon>) {
    repositories.purge_resets().await;
    let mut refreshes = Refreshes::default();
    loop {
        let listed = repositories.list();
        refreshes.start(&repositories, &daemon, listed);
        tokio::time::sleep(REFRESH_INTERVAL).await;
    }
}

/// The running refresh of each repository's seed. Dropping it aborts them,
/// as the daemon's end drops the task that refreshes.
#[derive(Default)]
struct Refreshes(HashMap<RepositoryId, JoinHandle<()>>);

impl Refreshes {
    /// Refresh the seed of each of `listed` on a task of its own, unless
    /// its last refresh still runs.
    fn start(
        &mut self,
        repositories: &Arc<Repositories>,
        daemon: &Arc<dyn Daemon>,
        listed: Vec<Repository>,
    ) {
        self.0.retain(|_, running| !running.is_finished());
        for repo in listed {
            let hash_map::Entry::Vacant(vacant) = self.0.entry(repo.id.clone()) else {
                continue;
            };
            let (repositories, daemon) = (repositories.clone(), daemon.clone());
            vacant.insert(tokio::spawn(async move {
                let refreshing = repositories.refresh_one(&*daemon, &repo);
                repositories
                    .slow_record
                    .pass("seed build", refreshing)
                    .await;
            }));
        }
    }
}

impl Drop for Refreshes {
    fn drop(&mut self) {
        for running in self.0.values() {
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
    /// Refresh every repository's seed at once, as [`run`] does, and wait
    /// for each refresh to end.
    pub async fn refresh_seeds(&self, daemon: &dyn Daemon) {
        let repositories = self.list();
        let refreshes = (repositories.iter()).map(|repo| self.refresh_one(daemon, repo));
        futures_util::future::join_all(refreshes).await;
    }

    /// Rebuild the seed of `repo` when its default branch or its settings
    /// changed since its snapshot, and alert its failure.
    async fn refresh_one(&self, daemon: &dyn Daemon, repo: &Repository) {
        if let Err(error) = self.refresh_seed(daemon, repo).await {
            let name = repo.display_name();
            let message = format!("Seed build for {name} failed: {error:#}");
            self.alert_seed_failed(daemon, About::named(None), message)
                .await;
        }
    }

    async fn refresh_seed(&self, daemon: &dyn Daemon, repo: &Repository) -> Result<()> {
        if self.seeds.first_refresh(&repo.id) {
            self.remove_earlier_daemons_container(daemon, repo).await;
        }
        let layout = Layout::of(repo);
        let plan = match (self.seed_plan(daemon, repo, &layout, Fetch::Refresh)).await? {
            SeedPlan::Build(plan) => *plan,
            SeedPlan::NoSeed => return self.discard_seed(daemon, repo, &layout).await,
            SeedPlan::Unavailable => {
                // Building on the host meanwhile would cost a full rebuild
                // there and another once the image is back.
                log!(
                    "seed of {}: its image is unavailable here; the seed keeps its snapshot",
                    repo.display_name()
                );
                return Ok(());
            }
        };
        // Only whether to wait for an admission: the admitted build reads
        // the tip again.
        match self.wanted_build(repo, &layout, &plan).await? {
            Some(queued) => {
                let queued = (queued, plan.jobs());
                self.build_when_admitted(daemon, repo, &layout, queued)
                    .await
            }
            None => Ok(()),
        }
    }

    /// Remove the step's container an earlier daemon's end left running in
    /// the seed worktree of `repository`, under the seed's gate, before a
    /// refresh plans or waits for a build, either of which a registry or
    /// memory pressure may hold up. Within one daemon's run, every build
    /// removes its containers before it ends.
    async fn remove_earlier_daemons_container(&self, daemon: &dyn Daemon, repo: &Repository) {
        let slot = self.seeds.slot(&repo.id);
        let _build = slot.gate().lock().await;
        self.remove_seed_container(daemon, repo).await;
    }

    /// The build the default branch's tip asks for under `plan`, or `None`
    /// when the snapshot holds it or it last failed.
    async fn wanted_build(
        &self,
        repo: &Repository,
        layout: &Layout,
        plan: &Plan,
    ) -> Result<Option<SeedBuild>> {
        let tip = git::seed::branch_commit(&repo.path, &plan.branch).await?;
        let wanted = (tip, plan.settings.clone());
        let installed =
            Snapshot::open(layout)?.map(|snapshot| (snapshot.commit, snapshot.settings));
        let failed = self.seeds.failure(&repo.id);
        let refresh = decide::refresh(&wanted, installed.as_ref(), failed.as_ref());
        if !refresh.keeps_failure() {
            self.seeds.record_result(&repo.id, None);
        }
        self.seeds
            .record_progress(&repo.id, Some(refresh.progress()));
        Ok((refresh == Refresh::Build).then_some(wanted))
    }

    /// Build the seed once the agent queue admits a build that runs its
    /// `jobs` so, at the default branch's tip then, so one build covers
    /// every commit that arrived while it waited. A failure before the
    /// admission counts against `queued`, the build that asked for it.
    async fn build_when_admitted(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        layout: &Layout,
        (queued, jobs): (SeedBuild, SeedJobs),
    ) -> Result<()> {
        let slot = self.seeds.slot(&repo.id);
        let _build = slot.gate().lock().await;
        if self.repository(&repo.id).await.is_err() {
            return Ok(());
        }
        let admission = match self.admitted_build(daemon, (&repo.id, jobs), &slot).await {
            Ok(admission) => admission,
            Err(error) => return self.record_build(daemon, repo, queued, Err(error)).await,
        };
        // A repository that no longer configures a seed loses it at the
        // next refresh, and a seed whose jobs changed meanwhile asks again
        // for the memory they take.
        let SeedPlan::Build(plan) = (self.seed_plan(daemon, repo, layout, Fetch::Refresh)).await?
        else {
            return Ok(());
        };
        let plan = *plan;
        if plan.jobs() != jobs {
            return Ok(());
        }
        let Some(build) = self.wanted_build(repo, layout, &plan).await? else {
            return Ok(());
        };
        let admitted = (&*slot, &*admission);
        let building = (self.seeds).start_building(&repo.id, (UnixTime::now(), build.0.clone()));
        let result = self
            .build_seed(daemon, repo, layout, (&plan, &build), admitted)
            .await;
        drop(building);
        self.record_build(daemon, repo, build, result).await
    }

    /// Remember how the build `build` of the seed of `repo` ended, and
    /// report its failures. A build protection stopped builds again once it
    /// fits. A failed build is not retried until the branch or the settings
    /// change or the daemon restarts; one whose soft steps alone failed
    /// built a current snapshot.
    async fn record_build(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        build: SeedBuild,
        result: Result<Vec<StepFailure>>,
    ) -> Result<()> {
        let stopped = matches!(&result, Err(error) if error.is::<SeedStopped>());
        let progress = decide::built(stopped, result.is_err());
        self.seeds.record_progress(&repo.id, Some(progress));
        self.seeds.record_stop(&repo.id, stopped);
        if stopped {
            return Ok(());
        }
        self.seeds
            .record_result(&repo.id, result.is_err().then_some(build));
        self.report_soft_failures(daemon, repo, &result?).await;
        Ok(())
    }

    /// Tell the user which soft steps of the repository's installed seed
    /// failed, so new workspaces start without their outputs.
    async fn report_soft_failures(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        failures: &[StepFailure],
    ) {
        let name = repo.display_name();
        for failure in failures {
            let message = format!(
                "Seed build for {name} kept the outputs of its other steps: {failure}; \
                 new workspaces start without its outputs"
            );
            self.alert_seed_failed(daemon, About::named(None), message)
                .await;
        }
    }

    /// The repository's seed settings, with its image read after `fetch`.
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

    /// Delete the seed of a repository that no longer configures one.
    async fn discard_seed(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        layout: &Layout,
    ) -> Result<()> {
        if !layout.root().exists() {
            return Ok(());
        }
        let _seed = self.stop_seed_build(&repo.id).await;
        let _git = self.gates.lock_git(&repo.id).await;
        self.ensure_available(&repo.id).await?;
        self.remove_seed(daemon, repo).await?;
        self.seeds.record_result(&repo.id, None);
        self.seeds.record_progress(&repo.id, None);
        Ok(())
    }

    /// Check the seed worktree out at `build`'s commit, build it under
    /// `plan` with the agent queue's `admission`, keep what it used for the
    /// next build's estimate and freeze the outputs. Returns how its soft
    /// steps failed. The caller holds `slot`'s gate. Repository removal
    /// cancels the build and waits for it to return, and protection's stop
    /// fails it with [`SeedStopped`]. A build in an image runs its steps
    /// in a container through `daemon`'s runtime.
    async fn build_seed(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        layout: &Layout,
        (plan, build): (&Plan, &SeedBuild),
        (slot, admission): (&SeedSlot, &dyn SeedAdmission),
    ) -> Result<Vec<StepFailure>> {
        let tip = &build.0;
        // Before the checkout, which a step's container left running by an
        // earlier build could write over.
        self.remove_seed_container(daemon, repo).await;
        {
            let _git = self.gates.lock_git(&repo.id).await;
            self.ensure_available(&repo.id).await?;
            check_out_seed(repo, layout, tip).await?;
        }
        // Under the gate, which keeps cache emptying out until the build ends.
        let caches = shoal_core::caches::directories(repo, &plan.caches)?;
        let previous = previous_build(layout, tip).await?;
        match &plan.image {
            Some(image) => log!(
                "seed build for {} at {tip} in {}",
                repo.path.display(),
                image.name
            ),
            None => log!("seed build for {} at {tip}", repo.path.display()),
        }
        let identity =
            StepIdentity::prepare(&self.paths, admission.scope_token(), &layout.worktree()).await?;
        let container = match &plan.image {
            Some(image) => {
                let mounts = caches.into_values();
                let containers = (daemon.containers(), &self.seeds, &*self.notifications as _);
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
            admission,
        )
        .await?;
        self.freeze_seed(repo, layout, plan, build, built.toolchains)
            .await?;
        // The new snapshot needs its own spare.
        self.seeds.want_spare();
        Ok(built.soft_failures)
    }

    /// The admission of a build of the seed of `repository` once the agent
    /// queue grants it, after healthy readings too when protection stopped
    /// the last build. Removal's cancel of the build `slot` ends the wait,
    /// and `shoal queue cancel` ends it as protection's stop does.
    async fn admitted_build<'a>(
        &self,
        daemon: &'a dyn Daemon,
        (repository, jobs): (&'a RepositoryId, SeedJobs),
        slot: &SeedSlot,
    ) -> Result<Box<dyn SeedAdmission + 'a>> {
        let after_stop = self.seeds.stopped_last(repository);
        let mut admission = daemon
            .queue()
            .admit_seed_build(repository, jobs, after_stop)
            .await?;
        let (mut cancel, mut stopped) = (slot.cancelled(), admission.stopped());
        tokio::select! {
            () = admission.admitted() => Ok(admission),
            _ = cancel.wait_for(|cancelled| *cancelled) => bail!("seed build cancelled"),
            _ = stopped.wait_for(|stopped| *stopped) => Err(SeedStopped.into()),
        }
    }

    /// Replace the snapshot with the outputs the seed worktree built with
    /// `toolchains`, cloning them while clones of the current snapshot go on
    /// and deleting the replaced one once nothing reads it. The caller holds the build slot,
    /// which keeps every other change to the snapshots out.
    async fn freeze_seed(
        &self,
        repo: &Repository,
        layout: &Layout,
        plan: &Plan,
        build: &SeedBuild,
        toolchains: Toolchains,
    ) -> Result<()> {
        let staged = Snapshot::stage(layout, &plan.settings.paths).await?;
        self.install_snapshot(repo, layout, staged, build, toolchains)
            .await?;
        let retired = layout.clone();
        off_runtime::run(move || retired.remove_retired()).await
    }

    /// Make `staged` the snapshot of the seed worktree built at `tip` with
    /// `toolchains`, checked under the Git gate while the repository is
    /// available, once the clones of the current snapshot end.
    async fn install_snapshot(
        &self,
        repo: &Repository,
        layout: &Layout,
        staged: Staged,
        (tip, settings): &SeedBuild,
        toolchains: Toolchains,
    ) -> Result<()> {
        let slot = self.seeds.slot(&repo.id);
        let _snapshot = slot.snapshot().write().await;
        let _git = self.gates.lock_git(&repo.id).await;
        self.ensure_available(&repo.id).await?;
        let worktree = layout.worktree();
        ensure!(
            git::seed::head(&worktree).await? == *tip,
            "the seed worktree moved during its build"
        );
        let files = git::seed::unmodified_files(&worktree).await?;
        let snapshots = self.snapshots(layout).await?;
        let keep = kept::retained_beside(&worktree, snapshots, tip, &settings.build).await?;
        let built = (tip.to_owned().into(), settings.to_owned(), toolchains);
        let layout = layout.clone();
        off_runtime::run(move || staged.install(&layout, built, files, &keep)).await
    }

    /// Give each repository's current snapshot a spare clone of its outputs,
    /// which the next new workspace takes instead of cloning them.
    pub async fn refill_spares(&self, daemon: &dyn Daemon) {
        for repo in self.list() {
            if let Err(error) = self.refill_spare(daemon, &repo.id).await {
                let name = repo.display_name();
                log!("seed spare for {name}: {error:#}");
            }
        }
    }

    /// Clone a spare of the repository's snapshot when it has none, a new
    /// workspace under its settings would start from the snapshot and the
    /// host has headroom for it.
    /// Starts clone and take the spare meanwhile.
    async fn refill_spare(&self, daemon: &dyn Daemon, id: &RepositoryId) -> Result<()> {
        let slot = self.seeds.slot(id);
        let _snapshot = slot.snapshot().read().await;
        // Read under the lock: a move or removal of the repository holds it.
        let Ok(repo) = self.repository(id).await else {
            return Ok(());
        };
        let layout = Layout::of(&repo);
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

    /// Whether memory and disk space are clear of their overload warning
    /// thresholds, so a spare adds no load to a strained host. A spare takes
    /// no admission in the agent queue, unlike a build.
    fn seed_headroom(&self, daemon: &dyn Daemon, layout: &Layout) -> bool {
        daemon
            .host()
            .clear_of_overload(&[self.paths.state.as_path(), layout.root()])
    }

    /// Tell the user, or the coordinator of the space `about` names, that a
    /// seed failed.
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
        curve: memory.curve(),
        after_stop: false,
        failed: !cut_short && built.is_err(),
    };
    admission.ran(run).await;
    built
}

/// What the current snapshot was built from, with the files changed between
/// its commit and `tip`, or `None` without a snapshot. The caller holds the
/// build slot, which keeps the snapshot from changing.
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
