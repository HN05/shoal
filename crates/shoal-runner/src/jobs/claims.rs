use std::{
    collections::BTreeMap,
    io::Write as _,
    os::unix::fs::OpenOptionsExt as _,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, ensure};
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

const PERMIT: &str = "ci-job";

/// A job reserves its memory while it is claimed, so a claim that hangs would
/// hold back every build.
pub const CLAIM_LIMIT: Duration = Duration::from_secs(10 * 60);

/// Held while the job launches: abandoning a launch stops its runner, which
/// may have taken the job.
type Launching = tokio::sync::Mutex<()>;

enum Claim {
    Started,
    Superseded,
    PermitsBusy,
    Withdrawn,
    Suspended,
}

struct Claimed<'a> {
    entry: &'a QueueEntry,
    place: &'a JobPlace,
    workspace: Option<&'a Workspace>,
    forge: &'a ForgeRepo,
    registration: &'a Registration,
    runner: &'a RunnerSettings,
    runtime: Option<&'a JobRuntime>,
    backend: &'a Backend,
    launching: &'a Launching,
}

impl Claimed<'_> {
    /// Every host job, and every job whose containers reach its workspace,
    /// needs one.
    fn workspace(&self) -> Result<&Workspace> {
        self.workspace
            .context("the job runs in its task space, which has no worktree")
    }
}

enum ClaimedSpace {
    Workspace(Box<Workspace>),
    /// The task space holds a job whose containers check out their own code.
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
    pub async fn admitted_jobs(&self, daemon: &dyn Daemon) -> Result<Vec<QueueEntry>> {
        Ok((daemon.queue().queue_entries().await?)
            .into_iter()
            .filter(|entry| entry.kind == QueueKind::Job && entry.state == QueueState::Starting)
            .collect())
    }

    /// A job that cannot start is passed over, which the user hears about.
    pub async fn claim_job(&self, daemon: &dyn Daemon, entry: &QueueEntry) {
        let error = match self.claim_within_limit(daemon, entry).await {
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

    async fn claim_within_limit(&self, daemon: &dyn Daemon, entry: &QueueEntry) -> Result<Claim> {
        let launching = Launching::default();
        let limit = async {
            tokio::time::sleep(CLAIM_LIMIT).await;
            drop(launching.lock().await);
        };
        tokio::select! {
            biased;
            claimed = self.try_claim_job(daemon, entry, &launching) => claimed,
            () = limit => {
                let minutes = CLAIM_LIMIT.as_secs() / 60;
                Err(anyhow!("it was not ready to run within {minutes} minutes"))
            }
        }
    }

    async fn try_claim_job(
        &self,
        daemon: &dyn Daemon,
        entry: &QueueEntry,
        launching: &Launching,
    ) -> Result<Claim> {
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
            launching,
        };
        let started = self.start_claimed(daemon, claim).await;
        match &started {
            Ok(Claim::Started) => {}
            Ok(Claim::PermitsBusy | Claim::Suspended) => self.give_way(daemon, &space).await,
            _ => discard_claimed_space(daemon, space.id()).await,
        }
        started
    }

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

    /// Records the claim before it takes a permit or runs anything, so the
    /// claim's end removes the space with what it holds, also after a restart.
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

    /// Should that fail, the space goes with its entry, and the next poll
    /// queues the job anew.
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

    async fn return_task_space(&self, id: &SpaceId) -> Result<()> {
        let (records, id) = (self.records.clone(), id.clone());
        self.store
            .write(move |tx| {
                records::forget_of(tx, &id);
                records.spaces().hide_job_space(tx, &id)
            })
            .await
    }

    /// A removal that fails is tried again until it succeeds.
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

    /// Records them before the workspace is checked out, takes a permit or runs
    /// anything, so the claim's end removes the workspace with what it holds,
    /// also after a restart. The entry keeps the job's slot until
    /// [`Self::take_over_entry`], so a claim that cannot go on puts the job back.
    pub async fn record_claimed_workspace<'a>(
        &self,
        daemon: &'a dyn Daemon,
        entry: &'a QueueEntry,
        forge: &ForgeRepo,
        job: &'a QueuedJob,
    ) -> Result<Box<dyn RecordedJobWorkspace<'a> + 'a>> {
        let space = entry.space().context("the job's entry names no space")?;
        let claim = self.new_claim(daemon, entry, space, forge, job).await?;
        let at = (&job.run.commit, job.run.reference.as_deref());
        daemon
            .workspaces()
            .record_job_workspace(
                space,
                entry.job_repository()?,
                entry.name.as_str(),
                at,
                Box::new(move |tx| records::add(tx, &claim)),
            )
            .await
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
        let _launching = claim.launching.lock().await;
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

    async fn take_over_entry(&self, id: &shoal_ids::queue_entry_ids::QueueEntryId) -> Result<()> {
        let (records, id) = (self.records.clone(), id.to_owned());
        self.store
            .write(move |db| records.queue().remove_queue_entry(db, &id))
            .await
    }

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

    async fn job_fifo(&self, claim: &Claimed<'_>, job: &QueuedJob) -> Result<Option<PathBuf>> {
        let repository_id = claim.entry.job_repository()?;
        if self.job_cost(repository_id, job).await?.jobs.is_none() {
            return Ok(None);
        }
        let repository = shoal_store::repositories::repository(&self.store.state(), repository_id)
            .context("the job's repository is no longer registered")?;
        super::jobserver::fifo(&Layout::of(&repository), &claim.place.space)
    }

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

    async fn withdraw_claimed(&self, entry: &QueueEntry) {
        let forgotten = match entry.job_repository() {
            Ok(repository) => self.forget_job_entries(repository).await,
            Err(error) => Err(error),
        };
        if let Err(error) = forgotten {
            log!("runner: {error:#}");
        }
    }

    /// An entry that went meanwhile, as its repository's runner was turned off,
    /// leaves no space behind.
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

    /// Removes the job's space unless the claim took it for the job's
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

async fn discard_claimed_space(daemon: &dyn Daemon, id: &SpaceId) {
    if let Err(error) = daemon.workspaces().remove_claimed_space(id).await {
        log!("runner: {error:#}");
    }
}

/// The preset variables reach the steps through the runner's own environment,
/// which a workflow's `env` replaces on both forges, unlike the variables
/// [`job_env`] gives the runner.
pub(super) async fn preset_job_environment(
    daemon: &dyn Daemon,
    workspace: &Workspace,
) -> Result<BTreeMap<String, String>> {
    let settings = daemon.settings().workspace_settings(workspace).await?;
    let names = settings.setup.presets.as_deref().unwrap_or_default();
    Ok(presets::job_environment(names, &settings.env))
}

/// The files are readable by the user alone, and the links to the job's
/// `workspace` go where the runner looks for its working directory.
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

/// The workflow's `env` context and every step of a job get them besides the
/// runner's own environment.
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

/// The job's wrapper serves the API in the job's directory, which only the user
/// reaches and no container mounts.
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
