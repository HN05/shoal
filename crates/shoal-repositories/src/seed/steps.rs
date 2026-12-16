//! Running a seed build's commands in its worktree. Each runs in a process
//! group of its own, which is gone once the command ends.
use std::{
    fmt, fs,
    io::{Read as _, Seek as _, Write as _},
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use rustix::{
    io::Errno,
    process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid},
};
use shoal_core::{env::Environment, jobserver::Jobserver, paths::Paths};
use shoal_daemon_base::log;
use shoal_protocol::scope_tokens::ScopeToken;
use tokio::{process::Command, sync::watch};

use super::{
    build::{Build, Previous, Step, Toolchains},
    builds::Plan,
    container::StepContainer,
};
mod memory;
mod scope;
pub(super) use memory::BuildMemory;

/// Longest a seed build may run before it is killed and reported.
const BUILD_TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);

/// Protection stopped the seed build, which builds again once it fits.
#[derive(Debug)]
pub(crate) struct SeedStopped;

impl fmt::Display for SeedStopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("protection stopped the seed build")
    }
}

impl std::error::Error for SeedStopped {}

/// What a seed build that went to its end built with, and how its soft
/// steps failed.
pub(super) struct Built {
    pub(super) toolchains: Toolchains,
    pub(super) soft_failures: Vec<StepFailure>,
}

/// A step that ran to its end and exited non-zero.
pub(super) struct StepFailure {
    label: String,
    code: i32,
    log: PathBuf,
}

impl fmt::Display for StepFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { label, code, log } = self;
        write!(
            f,
            "{label} exited with {code}; output is in {}",
            log.display()
        )
    }
}

/// Run the seed build in its worktree, writing its output to `log`: name
/// each preset's toolchain, reset the outputs `previous` left that this build
/// would not reuse, then run the build's commands in order, until one that
/// is not soft fails, the build times out, `cancel` is set or protection
/// stops it, telling `memory` what it holds. The daemon, which inherited
/// `inherited`, runs the commands, each in `container` for a build in an
/// image.
pub(super) async fn run_build(
    (plan, inherited): (&Plan, &Environment),
    previous: Option<&Previous>,
    (worktree, log): (&Path, &Path),
    (cancel, identity): (watch::Receiver<bool>, &StepIdentity<'_>),
    (memory, container): (&BuildMemory<'_>, Option<&StepContainer<'_>>),
) -> Result<Built> {
    let mut steps = Steps::new(
        (plan, inherited),
        (worktree, log),
        (cancel, identity),
        (memory, container),
    )?;
    let toolchains = identify_toolchains(&mut steps, &plan.settings.build).await?;
    let resets = (plan.settings.build).resets(previous, &plan.settings, &toolchains);
    let mut soft_failures = Vec::new();
    for step in plan.settings.build.steps(&resets) {
        soft_failures.extend(steps.run(&step).await?);
    }
    Ok(Built {
        toolchains,
        soft_failures,
    })
}

/// Run each preset's toolchain command and keep what it printed.
async fn identify_toolchains(steps: &mut Steps<'_>, build: &Build) -> Result<Toolchains> {
    let mut toolchains = Toolchains::new();
    for (preset, step) in build.toolchain_steps() {
        toolchains.insert(preset, steps.capture(&step).await?);
    }
    Ok(toolchains)
}

/// What a seed build's steps act as: its task space, through the space's
/// scope token at the daemon that issued it, with the push gate that holds
/// their pushes to the space's `push` permission, which the system space
/// above it denies.
pub(super) struct StepIdentity<'a> {
    token: &'a ScopeToken,
    state_dir: &'a Path,
    gate: shoal_git::push_gates::Launch,
}

impl<'a> StepIdentity<'a> {
    /// The identity of the steps that run in `worktree` with `token`,
    /// which the daemon of `paths` issued.
    pub(super) async fn prepare(
        paths: &'a Paths,
        token: &'a ScopeToken,
        worktree: &Path,
    ) -> Result<Self> {
        Ok(Self {
            token,
            state_dir: &paths.state,
            gate: shoal_git::push_gates::Launch::prepare(paths, worktree).await?,
        })
    }

    /// Have `command` act as this identity, over `inherited`, the daemon's
    /// environment.
    fn apply(&self, command: &mut Command, inherited: &Environment) -> Result<()> {
        command
            .env(shoal_core::env::SCOPE_TOKEN, self.token.expose())
            .env(shoal_core::env::STATE_DIR, self.state_dir);
        self.gate.apply(command, inherited)
    }
}

/// Runs a seed build's commands one at a time in its worktree, each in the
/// log, until the build's deadline.
struct Steps<'a> {
    plan: &'a Plan,
    /// The environment the daemon inherited.
    inherited: &'a Environment,
    identity: &'a StepIdentity<'a>,
    worktree: &'a Path,
    log: &'a Path,
    output: fs::File,
    deadline: tokio::time::Instant,
    cancel: watch::Receiver<bool>,
    /// Set once protection stopped the build.
    stop: watch::Receiver<bool>,
    memory: &'a BuildMemory<'a>,
    /// The container each step runs in, for a build in an image.
    container: Option<&'a StepContainer<'a>>,
}

impl<'a> Steps<'a> {
    fn new(
        (plan, inherited): (&'a Plan, &'a Environment),
        (worktree, log): (&'a Path, &'a Path),
        (cancel, identity): (watch::Receiver<bool>, &'a StepIdentity<'a>),
        (memory, container): (&'a BuildMemory<'a>, Option<&'a StepContainer<'a>>),
    ) -> Result<Self> {
        Ok(Self {
            plan,
            inherited,
            identity,
            worktree,
            log,
            output: fs::File::create(log).with_context(|| format!("create {}", log.display()))?,
            deadline: tokio::time::Instant::now() + BUILD_TIMEOUT,
            cancel,
            stop: memory.admission.stopped(),
            memory,
            container,
        })
    }

    /// Run `step`, writing its output to the log. Returns how a soft step
    /// failed; any other failure is an error.
    async fn run(&mut self, step: &Step) -> Result<Option<StepFailure>> {
        writeln!(self.output, "$ {}", step.label)?;
        let stdout = self.output.try_clone()?;
        let status = self.wait(step, &stdout).await?;
        match self.failure(step, status) {
            Some(failure) if !step.soft => bail!("{failure}"),
            soft => Ok(soft),
        }
    }

    /// Run `step` and return what it printed to standard output, which the
    /// log gets too.
    async fn capture(&mut self, step: &Step) -> Result<String> {
        writeln!(self.output, "$ {}", step.label)?;
        let mut stdout = tempfile::tempfile()?;
        let waited = self.wait(step, &stdout).await;
        let mut printed = Vec::new();
        stdout.seek(std::io::SeekFrom::Start(0))?;
        stdout.read_to_end(&mut printed)?;
        self.output.write_all(&printed)?;
        if let Some(failure) = self.failure(step, waited?) {
            bail!("{failure}");
        }
        Ok(String::from_utf8_lossy(&printed).into_owned())
    }

    /// How `step` failed when it exited with `status`, or `None` when it
    /// succeeded.
    fn failure(&self, step: &Step, status: ExitStatus) -> Option<StepFailure> {
        (!status.success()).then(|| StepFailure {
            label: step.label.clone(),
            code: shoal_core::execution::exit_code(status),
            log: self.log.to_owned(),
        })
    }

    async fn until_stopped<T>(
        &mut self,
        step: &Step,
        work: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        tokio::select! {
            biased;
            _ = self.cancel.wait_for(|cancelled| *cancelled) => bail!("seed build cancelled"),
            _ = self.stop.wait_for(|stopped| *stopped) => Err(SeedStopped.into()),
            _ = tokio::time::sleep_until(self.deadline) => bail!(
                "the seed build timed out after {} minutes in {}; output is in {}",
                BUILD_TIMEOUT.as_secs() / 60, step.label, self.log.display()
            ),
            result = work => result,
        }
    }

    /// Run `step`, its standard output to `stdout` and its errors to the
    /// log, until it exits, the build's deadline passes or `cancel` is set,
    /// and return how it exited. Whatever it leaves in its process group,
    /// or of its container, is gone before this returns.
    async fn wait(&mut self, step: &Step, stdout: &fs::File) -> Result<ExitStatus> {
        if let Some(container) = self.container {
            container.record_launch()?;
        }
        let waited = self.wait_in_group(step, stdout).await;
        if let Some(container) = self.container {
            container.remove().await;
        }
        waited
    }

    /// [`Self::wait`] for `step`'s process group, which is gone once this
    /// returns.
    async fn wait_in_group(&mut self, step: &Step, stdout: &fs::File) -> Result<ExitStatus> {
        let mut command = step_command(
            step,
            (self.plan, self.inherited),
            (self.identity, self.memory.jobserver(), self.container),
            self.worktree,
            stdout,
            &self.output,
        )?;
        let prepare = scope::Scope::for_step(&mut command, self.inherited);
        let scope = self.until_stopped(step, prepare).await?;
        let mut child = command
            .spawn()
            .with_context(|| format!("launch {}", step.label))?;
        let group = child.id().context("seed build process ID unavailable")? as i32;
        // Dropping the build, as daemon shutdown does, kills its whole group.
        let mut guard = GroupGuard(Some(group));
        self.memory.admission.runs_in(Some(group as u32));
        let path = scope.as_ref().map(|scope| scope.path.as_path());
        let kills = memory::Kills::baseline(group as u32, path);
        let memory = self.memory;
        let probe = memory::Probe::of(self.container, (group as u32, path));
        let running = async {
            tokio::select! {
                result = exited(group) => result,
                never = memory.follow(probe) => never,
            }
        };
        let stopped = self.until_stopped(step, running).await;
        // The leader is not reaped yet, so its ID still names this group
        // alone: nothing else can have taken it.
        kill_group(group);
        // Before the leader is reaped, after which another group may take
        // its ID and the build's OOM score with it.
        self.memory.admission.runs_in(None);
        let status = child.wait().await?;
        let killed = kills.killed();
        group_gone(group).await;
        guard.0 = None;
        // Only once the guard is disarmed: a shutdown that ends this future
        // during the read must not signal a group that has taken the ID.
        let oom = match self.container {
            // The runtime runs the container's processes outside the CLI's
            // control group, which then counts none of their kills.
            Some(container) => container.oom_killed().await,
            None => killed,
        };
        self.memory.step_ended(status, stopped.is_err(), oom);
        if let Some(scope) = scope {
            scope.stop().await?;
        }
        stopped?;
        Ok(status)
    }
}

/// `step` as its own process group in the seed worktree, with the
/// repository's `[env]` and none of the Shoal variables or secrets of
/// `inherited`, the daemon's environment, printing to `stdout` and `stderr`.
/// It acts as `identity`, its task space, which the system space above
/// denies every permission. In `container`, the runtime's CLI runs it there
/// and passes it the `[env]` alone, with the Git config that denies its
/// pushes in place of the gate, whose helper it cannot reach.
fn step_command(
    step: &Step,
    (plan, inherited): (&Plan, &Environment),
    (identity, jobserver, container): (
        &StepIdentity<'_>,
        Option<&Jobserver>,
        Option<&StepContainer<'_>>,
    ),
    worktree: &Path,
    stdout: &fs::File,
    stderr: &fs::File,
) -> Result<Command> {
    let environment = &plan.settings.environment;
    let argv = match container {
        Some(container) => container.argv(&step.argv, worktree, environment)?,
        None => step.argv.clone(),
    };
    let (program, args) = argv.split_first().context("empty seed command")?;
    let mut command = Command::new(program);
    // Set first: the push gate reads relative Git config paths from it.
    command.args(args).current_dir(worktree);
    // The daemon's own Shoal variables and repository describe no workspace
    // of the seed's.
    shoal_core::env::hand_down(command.as_std_mut());
    shoal_core::env::without_shoal_variables(command.as_std_mut(), inherited);
    shoal_core::env::without_inherited_secrets(command.as_std_mut(), inherited);
    shoal_core::env::apply_configured(&mut command, environment);
    identity.apply(&mut command, inherited)?;
    if let Some(container) = container {
        container.deny_pushes(&mut command);
    }
    if let Some(jobserver) = jobserver {
        let configured = |name: &str| shoal_core::env::configured_var(environment, name, inherited);
        command.envs(jobserver.environment(command.as_std(), configured));
        jobserver.pass_to(command.as_std_mut());
    }
    command
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        .process_group(0)
        .kill_on_drop(true);
    Ok(command)
}

/// Kills a seed build's process group when dropped before the build has
/// confirmed the group is empty. Until then a member or the unreaped leader
/// keeps the group ID, so the signal cannot reach another process.
struct GroupGuard(Option<i32>);

impl Drop for GroupGuard {
    fn drop(&mut self) {
        if let Some(group) = self.0 {
            kill_group(group);
        }
    }
}

/// SIGKILL to each member of process `group`, which may have none left.
fn kill_group(group: i32) {
    if let Some(group) = Pid::from_raw(group) {
        let _ = kill_process_group(group, Signal::KILL);
    }
}

/// How long killed members of a seed build's group may take to exit before
/// the wait is logged.
const GROUP_EXIT_WARNING: Duration = Duration::from_secs(30);

/// Wait until no live process remains in `group`, so nothing writes to the
/// seed worktree once this returns; the caller keeps the seed slot meanwhile,
/// so removal waits too. A zombie counts as gone: it runs no code, and in a
/// container without an init process nothing may ever reap it.
async fn group_gone(group: i32) {
    let started = tokio::time::Instant::now();
    let mut warned = false;
    let mut check_failed = false;
    loop {
        match shoal_core::process::identity::group_alive(group as u32).await {
            Ok(false) => return,
            Ok(true) => {
                if !warned && started.elapsed() >= GROUP_EXIT_WARNING {
                    log!("seed build group {group} survives SIGKILL; waiting for it to exit");
                    warned = true;
                }
            }
            // A failed check counts as alive, so nothing writes once this
            // returns.
            Err(error) => {
                if !check_failed {
                    log!(
                        "cannot check seed build group {group}; waiting for it to exit: {error:#}"
                    );
                    check_failed = true;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Wait for the process `pid` to exit without reaping it.
async fn exited(pid: i32) -> Result<()> {
    let pid = Pid::from_raw(pid).context("seed build process ID unavailable")?;
    tokio::task::spawn_blocking(move || {
        loop {
            match waitid(
                WaitId::Pid(pid),
                WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
            ) {
                Ok(_) => return Ok(()),
                Err(Errno::INTR) => {}
                Err(error) => return Err(error).context("wait for setup.seed.command"),
            }
        }
    })
    .await?
}
