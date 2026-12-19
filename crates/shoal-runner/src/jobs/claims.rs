//! Claiming the jobs admission admitted: each runs the forge's runner in a
//! workspace of its own, or in its task space when it needs no worktree.
use std::{
    collections::BTreeMap,
    io::Write as _,
    os::unix::fs::OpenOptionsExt as _,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use shoal_core::{
    config::{Runner as RunnerSettings, presets},
    fsutil::copy::clone_or_copy_keeping_times,
    process::machine::hostname,
    tmp_dirs::Layout,
};
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_daemon_base::containers::{ContainerOwner, JobRuntime};
use shoal_forge::ci::runner::{
    Installation, JobBackend, JobCommand, JobContainers, JobLaunch, RunnerRequests,
};
use shoal_forge_types::ForgeRepo;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    alerts::AlertKind,
    env,
    model::{QueueEntry, QueuedJob, Workspace},
    paths::MAX_SOCKET_PATH_LEN,
    state::{QueueKind, QueueState},
};

use super::backend::{Backend, Reach, job_backend};
use super::claimed::records;
use super::{ClaimedJob, Registration, host_labels};
use crate::{
    Runner,
    daemon::{Daemon, JobEngine, JobPlace, JobWrapper, RecordedJobWorkspace},
    log,
    time::UnixTime,
};

/// The name of the lease a job holds from the repository's permit pool.
const PERMIT: &str = "ci-job";

/// How a claim ended.
enum Claim {
    Started,
    /// The job's PR moved on, so its run is superseded and was cancelled.
    Superseded,
    /// The permit pool is full, so the job waits again.
    PermitsBusy,
    /// The repository's runner was turned off, so the job leaves the queue.
    Withdrawn,
    /// The system shuts down, so the job waits for the queue to admit it again.
    Suspended,
}

/// What starting a claimed job needs.
struct Claimed<'a> {
    entry: &'a QueueEntry,
    /// The space the job runs in and the directory its runner runs in.
    place: &'a JobPlace,
    /// The workspace the job runs in; none for a job in its task space.
    workspace: Option<&'a Workspace>,
    forge: &'a ForgeRepo,
    registration: &'a Registration,
    runner: &'a RunnerSettings,
    /// The runtime of this machine's container jobs, if any.
    runtime: Option<&'a JobRuntime>,
    backend: &'a Backend,
}

impl Claimed<'_> {
    /// The workspace of a job that needs one, which every host job and
    /// every job whose containers reach its workspace does.
    fn workspace(&self) -> Result<&Workspace> {
        self.workspace
            .context("the job runs in its task space, which has no worktree")
    }
}

/// Where a claimed job runs.
enum ClaimedSpace {
    /// A workspace from the seed at the job's commit.
    Workspace(Box<Workspace>),
    /// Its task space, for a job whose containers check out their own code.
    Task(SpaceId),
}

impl ClaimedSpace {
    fn id(&self) -> &SpaceId {
        match self {
            Self::Workspace(workspace) => &workspace.id,
            Self::Task(id) => id,
        }
    }

    fn workspace(&self) -> Option<&Workspace> {
        match self {
            Self::Workspace(workspace) => Some(workspace.as_ref()),
            Self::Task(_) => None,
        }
    }
}

impl Runner {
    /// The job entries admission admitted, which the runner claims.
    pub async fn admitted_jobs(&self, daemon: &dyn Daemon) -> Result<Vec<QueueEntry>> {
        Ok((daemon.queue().queue_entries().await?)
            .into_iter()
            .filter(|entry| entry.kind == QueueKind::Job && entry.state == QueueState::Starting)
            .collect())
    }

    /// Claim the admitted job `entry`. One that cannot start is passed over,
    /// which the user hears about.
    pub async fn claim_job(&self, daemon: &dyn Daemon, entry: &QueueEntry) {
        let error = match self.try_claim_job(daemon, entry).await {
            Ok(Claim::Started) => return,
            Ok(Claim::Superseded) => None,
            Ok(Claim::Withdrawn) => return self.withdraw_claimed(entry).await,
            Ok(Claim::PermitsBusy) => {
                if let Ok(repository) = entry.job_repository() {
                    self.jobs.found_permits_busy(repository);
                }
                return self.return_claimed(entry).await;
            }
            Ok(Claim::Suspended) => return self.return_claimed(entry).await,
            Err(error) => Some(error),
        };
        if let Err(error) = self.pass_over_claimed(entry).await {
            log!("runner: {error:#}");
        }
        if let Some(error) = error {
            let message = format!(
                "CI job {} did not start; the forge keeps it for other runners: {error:#}",
                entry.name
            );
            let about = About::named(Some(&entry.name));
            let alert = NewAlert::shoal(AlertKind::RunnerFailed, about, message);
            self.notifications
                .notify(daemon.coordinators(), alert)
                .await;
        }
    }

    async fn try_claim_job(&self, daemon: &dyn Daemon, entry: &QueueEntry) -> Result<Claim> {
        let job = entry.job.as_deref().context("the entry names no job")?;
        let repository = entry.job_repository()?;
        let config = self.config();
        let settings = daemon
            .settings()
            .repository_settings_from(&config, repository)
            .await?;
        if !settings.runner.enabled {
            return Ok(Claim::Withdrawn);
        }
        if daemon.queue().queue_suspended() {
            return Ok(Claim::Suspended);
        }
        let registration = (self.runner_registration(repository).await?)
            .context("the repository's runner is no longer registered")?;
        let forge = self.forges.forge(&registration.forge_repository).await?;
        if (self.cancel_if_superseded(daemon, &entry.name, &forge, &job.run)).await? {
            return Ok(Claim::Superseded);
        }
        let runtime = self.job_runtime(daemon, &forge).await;
        let backend = job_backend(&job.job.labels, std::env::consts::OS, runtime.clone())?;
        let space = (self.claim_space(daemon, entry, &forge, job, &backend)).await?;
        let place = self.claimed_place(entry, &space);
        let claim = Claimed {
            entry,
            place: &place,
            workspace: space.workspace(),
            forge: &forge,
            registration: &registration,
            runner: &settings.runner,
            runtime: runtime.as_ref(),
            backend: &backend,
        };
        let started = self.start_claimed(daemon, claim).await;
        match &started {
            Ok(Claim::Started) => {}
            Ok(Claim::PermitsBusy | Claim::Suspended) => self.give_way(daemon, &space).await,
            _ => discard_claimed_space(daemon, space.id()).await,
        }
        started
    }

    /// Record the claim of `entry`'s job in the space it runs in: a
    /// workspace from the seed for a job whose `backend` needs a worktree,
    /// else its task space.
    async fn claim_space(
        &self,
        daemon: &dyn Daemon,
        entry: &QueueEntry,
        forge: &ForgeRepo,
        job: &QueuedJob,
        backend: &Backend,
    ) -> Result<ClaimedSpace> {
        Ok(match backend.needs_worktree() {
            true => {
                let workspace = self.create_claimed_workspace(daemon, entry, forge, job);
                ClaimedSpace::Workspace(Box::new(workspace.await?))
            }
            false => ClaimedSpace::Task(self.claim_task_space(daemon, entry, forge, job).await?),
        })
    }

    /// Where the runner of `entry`'s job runs in `space`: a workspace's
    /// worktree, or the job's directory under the state directory.
    fn claimed_place(&self, entry: &QueueEntry, space: &ClaimedSpace) -> JobPlace {
        let directory = match space {
            ClaimedSpace::Workspace(workspace) => workspace.path.clone(),
            ClaimedSpace::Task(_) => self.job_directory(&entry.id),
        };
        JobPlace {
            space: space.id().clone(),
            directory,
        }
    }

    /// Record the claim of `entry`'s job in its task space, which shows it
    /// from then on, without a worktree, a fetch or the repository's Git
    /// gate. It records the claim before it takes a permit or runs
    /// anything, so the claim's end removes the space with what it holds,
    /// also after a restart.
    async fn claim_task_space(
        &self,
        daemon: &dyn Daemon,
        entry: &QueueEntry,
        forge: &ForgeRepo,
        job: &QueuedJob,
    ) -> Result<SpaceId> {
        let space = entry.space().context("the job's entry names no space")?;
        let claim = self.new_claim(daemon, entry, space, forge, job).await?;
        let (records, id) = (self.records.clone(), space.clone());
        (self.store)
            .write(move |tx| {
                records.spaces().show_job_space(tx, &id)?;
                records::add(tx, &claim)
            })
            .await?;
        Ok(space.clone())
    }

    /// Give `space`, whose claim gave way before the job started, back to
    /// the job as the task space it waits in again. Should that fail, the
    /// space goes with its entry, and the next poll queues the job anew.
    async fn give_way(&self, daemon: &dyn Daemon, space: &ClaimedSpace) {
        let returned = match space {
            ClaimedSpace::Workspace(workspace) => {
                daemon
                    .workspaces()
                    .return_job_workspace(&workspace.id)
                    .await
            }
            ClaimedSpace::Task(id) => self.return_task_space(id).await,
        };
        if let Err(error) = returned {
            log!("runner: the claimed job's space could not wait again: {error:#}");
            discard_claimed_space(daemon, space.id()).await;
        }
    }

    /// Forget the claim of the task space `id` and hide it again without
    /// the claim's permit, where its job waits under its entry.
    async fn return_task_space(&self, id: &SpaceId) -> Result<()> {
        let (records, id) = (self.records.clone(), id.clone());
        self.store
            .write(move |tx| {
                records::forget_of(tx, &id);
                records.spaces().hide_job_space(tx, &id)
            })
            .await
    }

    /// Create the workspace `entry`'s job runs in, claimed by the job, and
    /// remove one whose checkout failed; a removal that fails is tried again
    /// until it succeeds.
    pub async fn create_claimed_workspace(
        &self,
        daemon: &dyn Daemon,
        entry: &QueueEntry,
        forge: &ForgeRepo,
        job: &QueuedJob,
    ) -> Result<Workspace> {
        let recorded = (self.record_claimed_workspace(daemon, entry, forge, job)).await?;
        let id = recorded.id().clone();
        let created = recorded.check_out().await;
        if created.is_err() {
            discard_claimed_space(daemon, &id).await;
        }
        created
    }

    /// Record the workspace `entry`'s job runs in, in the job's own space,
    /// and the job's claim there. It records them before the workspace is
    /// checked out, takes a permit or runs anything, so the claim's end
    /// removes the workspace with what it holds, also after a restart.
    pub async fn record_claimed_workspace<'a>(
        &self,
        daemon: &'a dyn Daemon,
        entry: &'a QueueEntry,
        forge: &ForgeRepo,
        job: &'a QueuedJob,
    ) -> Result<Box<dyn RecordedJobWorkspace<'a> + 'a>> {
        let space = entry.space().context("the job's entry names no space")?;
        let at = (&job.run.commit, job.run.reference.as_deref());
        let recorded = daemon.workspaces().record_job_workspace(
            space,
            entry.job_repository()?,
            entry.name.as_str(),
            at,
        );
        let recorded = recorded.await?;
        let id = recorded.id().clone();
        if let Err(error) = self.record_claim(daemon, entry, &id, forge, job).await {
            // The removal takes the repository's Git gate it holds.
            drop(recorded);
            discard_claimed_space(daemon, &id).await;
            return Err(error);
        }
        Ok(recorded)
    }

    async fn start_claimed(&self, daemon: &dyn Daemon, claim: Claimed<'_>) -> Result<Claim> {
        if let Some(pool) = &claim.runner.permit
            && !daemon
                .leases()
                .hold_permit(&claim.place.space, pool, PERMIT)
                .await?
        {
            return Ok(Claim::PermitsBusy);
        }
        let job = (claim.entry.job.as_deref()).context("the entry names no job")?;
        // Held until the launch is recorded, so a system shutdown, which
        // suspends the queue under the same gate, either stops the job with
        // the rest or finds it not started.
        let _admission = daemon.queue().claim_admission().await?;
        if daemon.queue().queue_suspended() {
            return Ok(Claim::Suspended);
        }
        let (command, wrapper) = self.job_command(daemon, &claim, job).await?;
        let runner = command.runner;
        let launched = (self.launch_claimed(daemon, &claim, command, wrapper)).await;
        if !matches!(launched, Ok(Claim::Started))
            && let Some(runner) = runner
            && let Err(error) = claim
                .forge
                .delete_runner(&self.forges.user_account(), runner)
                .await
        {
            log!("runner: {error:#}");
        }
        launched
    }

    /// Put in place what `command` needs and run it for `claim`'s job under
    /// `wrapper`, keeping the runner it registered for the job alone with
    /// the claim.
    async fn launch_claimed(
        &self,
        daemon: &dyn Daemon,
        claim: &Claimed<'_>,
        command: JobCommand,
        wrapper: JobWrapper,
    ) -> Result<Claim> {
        if let Some(runner) = command.runner {
            self.record_job_runner(&claim.entry.id, runner).await?;
        }
        if let Backend::Container { docker_host, .. } = claim.backend {
            (self.record_container_job(&claim.place.space, docker_host)).await?;
        }
        {
            // The sweep of unclaimed directories waits while one is filled.
            let _files = self.jobs.job_files().await;
            prepare_job_files(claim.workspace, &command).await?;
        }
        if daemon.queue().queue_suspended() {
            return Ok(Claim::Suspended);
        }
        self.take_over_entry(&claim.entry.id).await?;
        let execution = daemon
            .executions()
            .launch_job_command(claim.place, wrapper, command)
            .await?;
        self.record_job_execution(&claim.entry.id, execution)
            .await?;
        Ok(Claim::Started)
    }

    /// Record the job of `entry` as claimed in `space`, with the spaces
    /// its run links now. Its entry keeps the job's slot until
    /// [`Self::take_over_entry`], so a claim that cannot go on puts the job
    /// back.
    async fn record_claim(
        &self,
        daemon: &dyn Daemon,
        entry: &QueueEntry,
        space: &SpaceId,
        forge: &ForgeRepo,
        job: &QueuedJob,
    ) -> Result<()> {
        let claim = self.new_claim(daemon, entry, space, forge, job).await?;
        self.store.write(move |tx| records::add(tx, &claim)).await
    }

    /// The claim of `entry`'s job in `space`, with the spaces its run links
    /// now, which nothing ran yet.
    async fn new_claim(
        &self,
        daemon: &dyn Daemon,
        entry: &QueueEntry,
        space: &SpaceId,
        forge: &ForgeRepo,
        job: &QueuedJob,
    ) -> Result<records::Claim> {
        let repository = entry.job_repository()?;
        let linked = self.link_job(daemon, forge, repository, job.job.clone(), job.run.clone());
        let claimed = ClaimedJob {
            id: entry.id.clone(),
            repository_id: repository.clone(),
            space_id: space.to_owned(),
            execution_id: None,
            launched_at: None,
            job: super::bounds::with_bound_of(linked.await?, job),
            runner_id: None,
            taken: false,
        };
        let admitted = daemon.queue().take_admitted_job(&entry.id);
        Ok(records::Claim {
            may_use: admitted.and_then(|admitted| admitted.may_use),
            band: admitted.map(|admitted| admitted.band),
            ..records::Claim::new(claimed, UnixTime::now())
        })
    }

    /// The claimed job of the entry `id` takes over the slot its entry held.
    async fn take_over_entry(&self, id: &shoal_ids::queue_entry_ids::QueueEntryId) -> Result<()> {
        let (records, id) = (self.records.clone(), id.to_owned());
        self.store
            .write(move |db| records.queue().remove_queue_entry(db, &id))
            .await
    }

    /// The command that runs `claim`'s job on its backend, with its files in
    /// the job's directory, and what its wrapper holds for it.
    async fn job_command(
        &self,
        daemon: &dyn Daemon,
        claim: &Claimed<'_>,
        job: &QueuedJob,
    ) -> Result<(JobCommand, JobWrapper)> {
        let labels = host_labels(&claim.runner.labels, claim.runtime).names;
        let jobserver = self.job_fifo(claim, job).await?;
        let reached = jobserver.as_deref();
        let mut engine = None;
        let command = match claim.backend {
            Backend::Host => {
                self.host_job_command(daemon, claim, job, (&labels, reached))
                    .await
            }
            Backend::Container { docker_host, reach } => {
                let directory = self.job_directory(&claim.entry.id);
                let proxy = engine.insert(job_engine(&directory, docker_host)?);
                let served = format!("unix://{}", proxy.socket.display());
                let reaches = (*reach, reached);
                let containers = self.job_containers(daemon, (claim, job), served, reaches);
                let containers = containers.await?;
                let backend = JobBackend::Container(&containers);
                self.forge_job_command(claim, job, &labels, backend).await
            }
        }?;
        let wrapper = JobWrapper {
            log: self.job_directory(&claim.entry.id).join("job.log"),
            jobserver,
            engine,
        };
        Ok((command, wrapper))
    }

    /// The fifo of the jobserver `claim`'s job runs under, as
    /// [`super::jobserver::fifo`] places it; none for a job that runs under
    /// none, as its cost says.
    async fn job_fifo(&self, claim: &Claimed<'_>, job: &QueuedJob) -> Result<Option<PathBuf>> {
        let repository_id = claim.entry.job_repository()?;
        if self.job_cost(repository_id, job).await?.jobs.is_none() {
            return Ok(None);
        }
        let repository = shoal_store::repositories::repository(&self.store.state(), repository_id)
            .context("the job's repository is no longer registered")?;
        super::jobserver::fifo(&Layout::of(&repository), &claim.place.space)
    }

    /// The command that runs `claim`'s job on the host, with the variables
    /// of its workspace and those its workspace's presets give jobs, and
    /// `jobserver` named to its steps.
    async fn host_job_command(
        &self,
        daemon: &dyn Daemon,
        claim: &Claimed<'_>,
        job: &QueuedJob,
        (labels, jobserver): (&[String], Option<&Path>),
    ) -> Result<JobCommand> {
        let workspace = claim.workspace()?;
        let env = job_env(workspace, jobserver);
        let backend = JobBackend::Host { env: &env };
        let mut command = self.forge_job_command(claim, job, labels, backend).await?;
        let environment = preset_job_environment(daemon, workspace).await?;
        command.env.extend(environment);
        Ok(command)
    }

    /// The containers of `claim`'s `job` on the runtime API at `docker_host`,
    /// labelled with the job's space as this daemon's, with what `reach`
    /// gives them of the job's workspace and of `jobserver`.
    async fn job_containers(
        &self,
        daemon: &dyn Daemon,
        (claim, job): (&Claimed<'_>, &QueuedJob),
        docker_host: String,
        (reach, jobserver): (Reach, Option<&Path>),
    ) -> Result<JobContainers> {
        let owner = ContainerOwner::of_state(&self.paths.state);
        let (mounts, env) = match reach {
            Reach::Nothing => (Vec::new(), Vec::new()),
            Reach::Workspace => {
                let fork = self.runs_fork(claim.forge, job).await;
                (self.workspace_reach(daemon, claim.workspace()?, (fork, jobserver))).await?
            }
        };
        Ok(JobContainers {
            image: claim.runner.default_image.clone(),
            docker_host,
            labels: owner.job_labels(&claim.place.space),
            mounts,
            env,
        })
    }

    async fn forge_job_command(
        &self,
        claim: &Claimed<'_>,
        job: &QueuedJob,
        labels: &[String],
        backend: JobBackend<'_>,
    ) -> Result<JobCommand> {
        let program = self.runner_program(claim.forge)?;
        // Named for the claim: a job claimed again, after an earlier runner
        // took another job, may find that runner still registered.
        let claim_id: String = claim.entry.id.as_str().chars().take(8).collect();
        let name = format!("shoal-{}-{claim_id}", hostname());
        let cache = self.actions_cache.job_cache(&claim.entry.id);
        let launch = JobLaunch {
            runner: claim.registration.runner.as_ref(),
            program: &program,
            name: &name,
            work_dir: &self.job_directory(&claim.entry.id),
            labels,
            job: &job.job,
            backend,
            cache: cache.as_ref(),
        };
        claim
            .forge
            .job_command(&self.forges.user_account(), &launch)
            .await
    }

    /// Take the jobs of `entry`'s repository out of the queue, as its runner
    /// was turned off, logging a failure.
    async fn withdraw_claimed(&self, entry: &QueueEntry) {
        let forgotten = match entry.job_repository() {
            Ok(repository) => self.forget_job_entries(repository).await,
            Err(error) => Err(error),
        };
        if let Err(error) = forgotten {
            log!("runner: {error:#}");
        }
    }

    /// Put the admitted job of `entry` back in the queue, where it waits
    /// again in its space, logging a failure. One whose entry went
    /// meanwhile, as its repository's runner was turned off, leaves no
    /// space behind.
    async fn return_claimed(&self, entry: &QueueEntry) {
        let (records, id, space) = (
            self.records.clone(),
            entry.id.clone(),
            entry.space_id.clone(),
        );
        let returned = self.store.write(move |db| {
            if records.queue().job_space(&db.state(), &id).is_some() {
                return records.queue().return_job_entry(db, &id);
            }
            super::queue::remove_job_spaces(&*records, db, space.as_ref())
        });
        if let Err(error) = returned.await {
            log!("runner: {error:#}");
        }
    }

    /// Leave the job of `entry`, which the runner did not start, to other
    /// runners, removing its space unless the claim took it for the job's
    /// workspace, whose discard removes it.
    async fn pass_over_claimed(&self, entry: &QueueEntry) -> Result<()> {
        let job = entry.job.as_deref().context("the entry names no job")?;
        let records = self.records.clone();
        let (id, repository, handle) = (
            entry.id.clone(),
            entry.job_repository()?.clone(),
            job.job.handle.clone(),
        );
        self.store
            .write(move |tx| {
                let space = records.queue().job_space(&tx.state(), &id);
                records.queue().remove_queue_entry(tx, &id)?;
                super::queue::pass_over(&*records, tx, (&repository, &handle), space.as_ref())
            })
            .await
    }
}

/// Remove the space `id` that a claim could not use, a workspace or a task
/// space, logging a removal that fails.
async fn discard_claimed_space(daemon: &dyn Daemon, id: &SpaceId) {
    if let Err(error) = daemon.workspaces().remove_claimed_space(id).await {
        log!("runner: {error:#}");
    }
}

/// The variables the presets of the job workspace `workspace` give its job
/// where `[env]` does not set them. They reach the steps through the
/// runner's own environment, which a workflow's `env` replaces on both
/// forges, unlike the variables [`job_env`] gives the runner.
pub(super) async fn preset_job_environment(
    daemon: &dyn Daemon,
    workspace: &Workspace,
) -> Result<BTreeMap<String, String>> {
    let settings = daemon.settings().workspace_settings(workspace).await?;
    let names = settings.setup.presets.as_deref().unwrap_or_default();
    Ok(presets::job_environment(names, &settings.env))
}

/// Put in place what `command` needs before it runs: its files, readable by
/// the user alone, a copy of the runner's installation, and the links to the
/// job's `workspace` where the runner looks for its working directory.
async fn prepare_job_files(workspace: Option<&Workspace>, command: &JobCommand) -> Result<()> {
    for (path, contents) in &command.files {
        write_private(path, contents)?;
    }
    if let Some(installation) = &command.installation {
        copy_installation(installation).await?;
    }
    for link in &command.workspace_links {
        let workspace =
            workspace.context("the job's runner looks for a workspace it has none of")?;
        link_workspace(workspace, link)?;
    }
    Ok(())
}

fn link_workspace(workspace: &Workspace, link: &Path) -> Result<()> {
    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    std::os::unix::fs::symlink(&workspace.path, link)
        .with_context(|| format!("link {}", link.display()))
}

fn write_private(path: &Path, contents: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(contents.as_bytes()))
        .with_context(|| format!("write {}", path.display()))
}

/// Copy the entries of `installation`, cloned where the filesystem clones
/// files and copied otherwise.
async fn copy_installation(installation: &Installation) -> Result<()> {
    std::fs::create_dir_all(&installation.destination)
        .with_context(|| format!("create {}", installation.destination.display()))?;
    for entry in &installation.entries {
        let (source, destination) = (
            installation.source.join(entry),
            installation.destination.join(entry),
        );
        clone_or_copy_keeping_times(&source, &destination).await?;
    }
    Ok(())
}

/// The variables the workflow's `env` context and every step of a job get
/// besides the runner's own environment. With them, a job's steps find
/// their workspace, tell that they run on Shoal and reach the fifo of the
/// `jobserver` they run under.
pub(super) fn job_env(workspace: &Workspace, jobserver: Option<&Path>) -> Vec<(String, String)> {
    let mut env = vec![
        (
            env::WORKSPACE_PATH.into(),
            workspace.path.to_string_lossy().into_owned(),
        ),
        (env::SPACE.into(), workspace.id.to_string()),
    ];
    env.extend(jobserver.and_then(super::jobserver::variable));
    env
}

/// The API through which a job whose directory is `directory` reaches the
/// runtime at `docker_host`: its wrapper serves it in the job's directory,
/// which only the user reaches and no container mounts.
fn job_engine(directory: &Path, docker_host: &str) -> Result<JobEngine> {
    let upstream = (docker_host.strip_prefix("unix://"))
        .with_context(|| format!("the container API {docker_host} is no Unix socket"))?;
    let socket = directory.join("engine.sock");
    ensure!(
        socket.as_os_str().len() < MAX_SOCKET_PATH_LEN,
        "the CI job's container API socket path is too long: {}; use a shorter --state-dir",
        socket.display()
    );
    Ok(JobEngine {
        socket,
        upstream: PathBuf::from(upstream),
    })
}

#[cfg(test)]
mod tests;
