use anyhow::{Result, ensure};
use shoal_protocol::{hub::Machine, recovery::ReconcileOptions, space_names::SpaceSelector};
use shoal_selectors::Selector;

use super::{FailedSetup, Frontend, Settling, follow, unsettled, unverified};
use crate::{
    client::{
        connection::CommandPaths,
        preparation::{self, Preparing, Unprepared},
    },
    following::{self, error},
    model::{QueueEntry, Workspace},
    protocol::operations::{Failure, OperationSpec, Preparation, Prepared, QueuedLaunch},
    state::WorkspaceState,
};
use shoal_core::removal::UnsavedWork;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::hub::{Location, SelectedMachine};
use shoal_protocol::model::{WorktreeSelector, setup_command};

pub struct SetUp {
    pub workspace: Workspace,
    /// `None` when the user ignored setup's failure, so nothing that follows
    /// setup ran.
    pub post_setup: Option<Result<()>>,
    pub agent: Option<QueueEntry>,
}

impl SetUp {
    /// Runs the hook now when it did not run with setup.
    pub async fn finish(self, paths: &CommandPaths, frontend: &impl Frontend) -> Result<Workspace> {
        let prepared = self.finish_queuing(paths, frontend, None).await?;
        Ok(*prepared.workspace)
    }

    /// Runs the hook now, then queues `agent`, when they did not run with
    /// setup.
    pub async fn finish_queuing(
        self,
        paths: &CommandPaths,
        frontend: &impl Frontend,
        agent: Option<Box<QueuedLaunch>>,
    ) -> Result<Prepared> {
        match self.post_setup {
            Some(result) => result.map(|()| Prepared {
                workspace: Box::new(self.workspace),
                agent: self.agent,
            }),
            None => {
                let spec = OperationSpec::Prepare {
                    workspace: SpaceSelector::id(&self.workspace.id),
                    worktree: None,
                    steps: Preparation {
                        post_setup: true,
                        agent,
                        ..Default::default()
                    },
                };
                run(paths, frontend, spec).await
            }
        }
    }
}

/// A failure keeps the ready workspace and stops what would follow.
pub async fn run_post_setup(
    paths: &CommandPaths,
    frontend: &impl Frontend,
    workspace: &Workspace,
) -> Result<()> {
    let spec = OperationSpec::Prepare {
        workspace: SpaceSelector::id(&workspace.id),
        worktree: None,
        steps: Preparation {
            post_setup: true,
            ..Default::default()
        },
    };
    run::<Prepared>(paths, frontend, spec).await?;
    Ok(())
}

async fn run<T>(paths: &CommandPaths, frontend: &impl Frontend, spec: OperationSpec) -> Result<T>
where
    T: TryFrom<crate::protocol::operations::Outcome, Error = anyhow::Error>,
{
    let mut display = frontend.display();
    following::run(paths, (frontend.json(), frontend.env()), &mut display, spec).await
}

/// Both go on when this process goes. `None` means the workspace was deleted or
/// kept as it is.
pub async fn setup_workspace(
    paths: &CommandPaths,
    frontend: &impl Frontend,
    workspace: &Workspace,
    post_setup: bool,
) -> Result<Option<SetUp>> {
    prepare_settled(paths, frontend, workspace, setup_steps(post_setup)).await
}

/// Runs in the space the daemon of `machine`, else of the machine that has
/// the worktree, picks to reach it, on the machine that picked it. A
/// worktree that space holds without working there ends at a failure, since
/// deleting or accepting it would act on the space.
pub async fn setup_worktree(
    paths: &CommandPaths,
    frontend: &impl Frontend,
    worktree: WorktreeSelector,
    machine: Option<SelectedMachine>,
    post_setup: bool,
) -> Result<Option<SetUp>> {
    let asked = match machine {
        Some(machine) => paths.clone().for_listing(machine),
        None => paths.clone(),
    };
    let setup = crate::client::spaces::worktree_setup(&asked, worktree).await?;
    let steps = setup_steps(post_setup);
    match setup.worktree {
        Some(held) => {
            let there = match setup.machine {
                Some(home) => asked.for_listing(SelectedMachine {
                    name: home.name,
                    location: Location::Other(home.id),
                    online: true,
                }),
                None => asked,
            };
            (set_up_held(&there, frontend, &setup.workspace, held, steps).await).map(Some)
        }
        None => prepare_settled(paths, frontend, &setup.workspace, steps).await,
    }
}

/// Run setup, and the post-setup hook when `post_setup`, in the worktree
/// a space added and holds, which `workspace` gives as the space reaches
/// it. The preparation runs where the space does.
pub async fn set_up_added(
    paths: &CommandPaths,
    frontend: &impl Frontend,
    workspace: &Workspace,
    post_setup: bool,
) -> Result<SetUp> {
    let worktree = workspace.repository.worktree.id.clone();
    set_up_held(
        paths,
        frontend,
        workspace,
        worktree,
        setup_steps(post_setup),
    )
    .await
}

fn setup_steps(post_setup: bool) -> Preparation {
    Preparation {
        setup: true,
        post_setup,
        ..Default::default()
    }
}

/// A retry runs `steps` again.
async fn prepare_settled(
    paths: &CommandPaths,
    frontend: &impl Frontend,
    workspace: &Workspace,
    steps: Preparation,
) -> Result<Option<SetUp>> {
    let env = crate::env::without_secrets(frontend.env());
    let preparing = preparation::prepare(paths, (workspace, None), steps.clone(), env).await?;
    let prepared = follow(paths, frontend, preparing).await?;
    settle_setup(paths, frontend, prepared, Some(steps)).await
}

/// A failure ends it naming `shoal setup`, which retries it.
async fn set_up_held(
    paths: &CommandPaths,
    frontend: &impl Frontend,
    workspace: &Workspace,
    worktree: WorktreeId,
    steps: Preparation,
) -> Result<SetUp> {
    let env = crate::env::without_secrets(frontend.env());
    let prepared = (workspace, Some(worktree));
    let preparing = preparation::prepare(paths, prepared, steps, env).await?;
    match follow(paths, frontend, preparing).await? {
        Ok(prepared) => Ok(SetUp {
            workspace: *prepared.workspace,
            post_setup: Some(Ok(())),
            agent: prepared.agent,
        }),
        Err(unprepared) => {
            let number = workspace.repository.worktree.number;
            let retry = setup_command(number, unprepared.machine.as_ref());
            let failed = error(unprepared.failure);
            Err(failed.context(format!(
                "the setup of worktree w{number} failed; `{retry}` retries it"
            )))
        }
    }
}

/// A retried setup runs alone, leaving what follows it to the caller.
pub async fn follow_setup(
    paths: &CommandPaths,
    frontend: &impl Frontend,
    preparing: Preparing<'_, CommandPaths>,
) -> Result<Option<SetUp>> {
    let prepared = follow(paths, frontend, preparing).await?;
    settle_setup(paths, frontend, prepared, None).await
}

/// A retry runs `retry`, or else setup alone, whose caller runs what follows it
/// as after an ignored failure.
pub async fn settle_setup(
    paths: &CommandPaths,
    frontend: &impl Frontend,
    prepared: Result<Prepared, Unprepared>,
    retry: Option<Preparation>,
) -> Result<Option<SetUp>> {
    let unprepared = match prepared {
        Ok(prepared) => {
            return Ok(Some(SetUp {
                workspace: *prepared.workspace,
                post_setup: Some(Ok(())),
                agent: prepared.agent,
            }));
        }
        Err(unprepared) => unprepared,
    };
    let set_up = unprepared.set_up();
    let Unprepared {
        workspace,
        machine,
        failure,
    } = unprepared;
    match failure {
        Failure::SetupUnverified { exit_code } => {
            frontend.unverified(unverified(&workspace, exit_code))?;
            Ok(None)
        }
        // Nothing exists to ignore or delete until a retry creates it.
        failure @ Failure::WorktreeFailed { .. } => Err(error(failure)),
        Failure::HookFailed { .. } => Ok(Some(SetUp {
            workspace: *workspace,
            post_setup: Some(Err(error(failure))),
            agent: None,
        })),
        failure if set_up => Err(error(failure)),
        failure => {
            let machine = machine.as_ref();
            settle_failure(paths, frontend, &workspace, machine, failure, retry).await
        }
    }
}

/// Where the frontend cannot decide, fails and names the commands that do. A
/// workspace whose failure is ignored has not run its post-setup hook, and
/// neither has one retried without `retry`. A setup that did not start leaves
/// nothing to delete or ignore.
async fn settle_failure(
    paths: &CommandPaths,
    frontend: &impl Frontend,
    workspace: &Workspace,
    machine: Option<&Machine>,
    failure: Failure,
    retry: Option<Preparation>,
) -> Result<Option<SetUp>> {
    let reason = format!("{:#}", error(failure.clone()));
    let failed = FailedSetup {
        workspace,
        machine,
        error: &reason,
        ran: !matches!(failure, Failure::SetupNotStarted { .. }),
    };
    let Some(settling) = frontend.settle(&failed)? else {
        return Err(unsettled(workspace, failure));
    };
    match settling {
        Settling::Retry => return retry_setup(paths, frontend, workspace, retry).await,
        Settling::Delete => {
            delete_failed(paths, workspace).await?;
            return Ok(None);
        }
        Settling::Ignore => ignore_failure(paths, workspace).await?,
        Settling::Cancel => return Ok(None),
    }
    let inspection = crate::client::workspaces::inspect(SpaceSelector::id(&workspace.id))
        .send(paths)
        .await?;
    ensure!(
        inspection.workspace.state == WorkspaceState::Ready,
        "workspace setup did not complete"
    );
    Ok(Some(SetUp {
        workspace: inspection.workspace,
        post_setup: None,
        agent: None,
    }))
}

async fn retry_setup(
    paths: &CommandPaths,
    frontend: &impl Frontend,
    workspace: &Workspace,
    retry: Option<Preparation>,
) -> Result<Option<SetUp>> {
    let steps = retry.clone().unwrap_or(Preparation {
        setup: true,
        ..Default::default()
    });
    let retried = Box::pin(prepare_settled(paths, frontend, workspace, steps)).await?;
    Ok(retried.map(|set_up| SetUp {
        post_setup: set_up.post_setup.filter(|_| retry.is_some()),
        ..set_up
    }))
}

async fn delete_failed(paths: &CommandPaths, workspace: &Workspace) -> Result<()> {
    let selector = SpaceSelector::id(&workspace.id);
    crate::client::removal::remove(paths, selector, UnsavedWork::All).await?;
    eprintln!("Deleted workspace {}", workspace.name);
    Ok(())
}

/// Marks the workspace ready once its worktree verifies and no setup process
/// remains.
pub async fn ignore_failure(paths: &CommandPaths, workspace: &Workspace) -> Result<()> {
    let options = ReconcileOptions {
        repair: true,
        ..Default::default()
    };
    let selector = Some(SpaceSelector::id(&workspace.id));
    let reports = crate::client::recovery::reconcile(paths, selector, options).await?;
    let (name, number) = (&workspace.name, workspace.number);
    let issues = shoal_protocol::recovery::Report::issues_of(&reports);
    ensure!(
        reports
            .iter()
            .all(|r| r.workspace.state == WorkspaceState::Ready),
        "setup of {name} cannot be skipped: {issues}; stop its processes with `shoal stop {number}`, then retry",
        number = Selector::from(number)
    );
    Ok(())
}
