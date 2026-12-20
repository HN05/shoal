//! Preparing a workspace.
mod hook_turn;

use anyhow::{Result, bail, ensure};
use shoal_selectors::Selector;

use super::Reporter;
use crate::{
    caller::Caller,
    client::connection::CommandPaths,
    execution,
    following::Failed,
    forge::items::reference::ItemInput,
    hooks::{self, Hook, HookKind},
    model::{QueueEntry, Workspace},
    protocol::operations::preparation::{PreparationAction, PreparationEvent},
    protocol::operations::{Failure, QueuedLaunch, Step},
    queued_launches,
    state::WorkspaceState,
};
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::space_names::SpaceSelector;

/// Carry out the preparation of `workspace` a step at a time, as the
/// daemon answers, until the daemon ends it. It prepares `worktree` when
/// the space prepares a worktree it writes in place of its own.
pub(super) async fn prepare(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    worktree: Option<WorktreeId>,
    reporter: &Reporter<'_>,
) -> Result<()> {
    let worker = Worker {
        caller,
        reporter,
        workspace,
        worktree,
    };
    let mut event = PreparationEvent::Begun;
    loop {
        let worker_id = reporter.id.to_owned();
        let action =
            crate::client::operations::step_preparation(caller.paths, worker_id, event).await?;
        let Some(step) = action.step() else {
            return Ok(());
        };
        event = match worker.take(action).await {
            Ok(agent) => PreparationEvent::Done {
                step,
                agent: agent.map(Box::new),
            },
            Err(error) => PreparationEvent::Failed {
                step,
                failure: crate::following::failure(error),
            },
        };
    }
}

struct Worker<'a> {
    caller: Caller<'a>,
    reporter: &'a Reporter<'a>,
    workspace: SpaceSelector,
    worktree: Option<WorktreeId>,
}

impl Worker<'_> {
    /// Take `action`, a step the daemon recorded, and return the queue
    /// entry of the agent the queuing step queued.
    async fn take(&self, action: PreparationAction) -> Result<Option<QueueEntry>> {
        match action {
            PreparationAction::Create => self.create().await?,
            PreparationAction::SetUp { for_agent } => self.set_up(for_agent).await?,
            PreparationAction::Link { pr } => self.link(&pr).await?,
            PreparationAction::RunHook => self.run_hook().await?,
            PreparationAction::Queue { launch } => return self.queue(*launch).await.map(Some),
            PreparationAction::Defer { launch, pr } => {
                let workspace = self.inspect().await?;
                leave_waiting(self.caller.paths, &workspace, *launch, pr).await;
            }
            PreparationAction::End => bail!("a preparation that ended takes no step"),
        }
        Ok(None)
    }

    async fn inspect(&self) -> Result<Workspace> {
        let inspecting =
            crate::client::workspaces::inspect_in(self.workspace.clone(), self.worktree.clone());
        Ok(inspecting.send(self.caller.paths).await?.workspace)
    }

    /// Create the worktree, unless a worker before this one created it.
    async fn create(&self) -> Result<()> {
        self.reporter.step(Step::WorktreeStarted).await?;
        let workspace = self.inspect().await?;
        if workspace.checkout.is_pending() {
            create_worktree(self.caller.paths, &workspace, self.worktree.clone()).await?;
        }
        Ok(())
    }

    async fn set_up(&self, for_agent: bool) -> Result<()> {
        self.reporter.step(Step::SetupStarted).await?;
        let workspace = self.inspect().await?;
        set_up(self.caller, &workspace, self.worktree.clone(), for_agent).await?;
        self.reporter.step(Step::Ready).await
    }

    async fn link(&self, pr: &ItemInput) -> Result<()> {
        self.reporter.ensure_running()?;
        let workspace = self.inspect().await?;
        if crate::opened_pull::link_or_warn(self.caller.paths, &workspace.id, pr, None).await {
            self.reporter.reached(Step::PrLinked).await?;
        }
        Ok(())
    }

    /// Run the post-setup hook, which a workspace created without setup
    /// has none of, then let the agents that wait for the workspace's setup
    /// start.
    async fn run_hook(&self) -> Result<()> {
        let workspace = self.inspect().await?;
        if !workspace.setup_skipped {
            self.reporter.step(Step::PostSetupStarted).await?;
            let hooked = (&workspace, self.worktree.clone());
            let ran = run_post_setup_hook(self.caller, hooked, self.reporter).await;
            ran.map_err(|error| {
                Failed(Failure::HookFailed {
                    message: format!("{error:#}"),
                })
            })?;
        }
        if workspace.state == WorkspaceState::Ready {
            self.reporter.reached(Step::PostSetupEnded).await?;
        }
        Ok(())
    }

    /// Queue `launch` in the ready workspace, which the agent queue starts
    /// detached in the default host, and return its queue entry.
    async fn queue(&self, launch: QueuedLaunch) -> Result<QueueEntry> {
        let workspace = self.inspect().await?;
        let entry =
            queued_launches::queue_in_workspace(self.caller.paths, &workspace, launch, None)
                .await?;
        self.reporter.reached(Step::AgentQueued).await?;
        Ok(entry)
    }
}

/// Create the worktree `workspace` has yet to get, failing as the operation
/// reports it.
async fn create_worktree(
    paths: &CommandPaths,
    workspace: &Workspace,
    worktree: Option<WorktreeId>,
) -> Result<Workspace> {
    let selector = SpaceSelector::id(&workspace.id);
    let creating = crate::client::workspaces::create_pending_worktree(paths, selector, worktree);
    (creating.await).map_err(|error| {
        let message = format!("{error:#}");
        Failed(Failure::WorktreeFailed { message }).into()
    })
}

/// Run the setup command, in `worktree` when the space sets up a worktree
/// it writes in place of its own, then start the containers that start with
/// setup, for the agent that starts in the workspace when `for_agent`. A
/// space's containers run in the worktree it works in, so none start for
/// another.
async fn set_up(
    caller: Caller<'_>,
    workspace: &Workspace,
    worktree: Option<WorktreeId>,
    for_agent: bool,
) -> Result<Workspace> {
    let paths = caller.paths;
    let reached = worktree.is_some();
    let workspace = run_setup(caller, workspace, worktree).await?;
    if reached {
        return Ok(workspace);
    }
    let selector = SpaceSelector::id(&workspace.id);
    if let Err(error) = crate::client::leases::set_up_containers(paths, selector, for_agent).await {
        let message = format!("{error:#}");
        return Err(Failed(Failure::SetupFailed { message }).into());
    }
    Ok(workspace)
}

/// Run the setup command as a tracked execution; a setup whose processes
/// Shoal could not verify, or that never started, keeps its own error.
async fn run_setup(
    caller: Caller<'_>,
    workspace: &Workspace,
    worktree: Option<WorktreeId>,
) -> Result<Workspace> {
    let paths = caller.paths;
    let selector = SpaceSelector::Id(workspace.id.clone());
    let failure = match execution::setup(caller, selector, worktree.clone()).await {
        Ok(0) => None,
        Ok(code) => Some(format!("setup command exited with status {code}")),
        Err(error) if error.is::<execution::SetupVerificationFailure>() => return Err(error),
        Err(error) if error.is::<execution::SetupNotStarted>() => {
            // Why it did not start, below the context that says so.
            let causes: Vec<_> = error.chain().skip(1).map(ToString::to_string).collect();
            let message = causes.join(": ");
            return Err(Failed(Failure::SetupNotStarted { message }).into());
        }
        Err(error) => Some(format!("{error:#}")),
    };
    if let Some(message) = failure {
        return Err(Failed(Failure::SetupFailed { message }).into());
    }
    let workspace =
        crate::client::workspaces::inspect_in(SpaceSelector::id(&workspace.id), worktree)
            .send(paths)
            .await?
            .workspace;
    ensure!(
        workspace.state == WorkspaceState::Ready,
        "workspace setup did not complete"
    );
    Ok(workspace)
}

/// Run the configured `hooks.post_setup`, if any, until the operation is
/// cancelled.
async fn run_post_setup_hook(
    caller: Caller<'_>,
    (workspace, worktree): (&Workspace, Option<WorktreeId>),
    reporter: &Reporter<'_>,
) -> Result<()> {
    let paths = caller.paths;
    let selector = SpaceSelector::id(&workspace.id);
    let kind = HookKind::PostSetup;
    let command = crate::client::workspaces::hook(paths, selector, worktree, kind).await?;
    if let Some(command) = command {
        let space = crate::model::Space::from(workspace.clone());
        let configured_env = crate::settings::configured_environment(paths, &space).await?;
        let git_dir = crate::git::git_dir(&workspace.path).await?;
        let waiting = reporter.step(Step::PostSetupWaiting);
        let turn = hook_turn::take(&git_dir, waiting, reporter.cancelled());
        let Some(_turn) = turn.await? else {
            bail!("the operation was cancelled");
        };
        hooks::run_until(
            Hook::PostSetup,
            workspace,
            &command,
            (paths, caller.env),
            &configured_env,
            reporter.cancelled(),
        )
        .await?;
    }
    Ok(())
}

/// Leave `launch` waiting in the queue of `workspace`, whose setup failed,
/// to start once a retried setup readies it, linking `pr` then, and say so;
/// a refusal only warns.
async fn leave_waiting(
    paths: &CommandPaths,
    workspace: &Workspace,
    launch: QueuedLaunch,
    pr: Option<ItemInput>,
) {
    let queued = queued_launches::queue_for_setup(paths, workspace, launch, pr);
    let (name, number) = (&workspace.name, workspace.number);
    match queued.await {
        Ok(entry) => eprintln!(
            "{} waits for the setup of {name}; `shoal setup {number}` retries it",
            entry.agent,
            number = Selector::from(number)
        ),
        Err(error) => {
            eprintln!("warning: the agent of {name} cannot wait for its setup: {error:#}")
        }
    }
}
