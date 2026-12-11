//! `shoal pr revert`'s operation. The daemon records where the revert
//! stands before each step, and answers each report with the step to take
//! next, so a worker a restarted daemon starts carries on from there.
use anyhow::{Result, anyhow};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::revert::{
    RevertAction, RevertEnd, RevertEvent, RevertOutcome, RevertStep,
};
use shoal_refs::BranchName;

use super::Reporter;
use crate::{
    caller::Caller,
    client::connection::CommandPaths,
    client::preparation::{self, NewWorkspace, Preparing},
    model::Workspace,
    protocol::operations::{OperationRef, Preparation, WorkspaceStart},
    repository::Selector,
};
use shoal_protocol::links::OpenOutcome;
use shoal_protocol::reach::Question;
use shoal_protocol::removal::UnsavedWork;
use shoal_protocol::space_names::SpaceSelector;

/// Carry out the revert `revert` a step at a time, as the daemon answers.
pub(super) async fn revert(
    caller: Caller<'_>,
    revert: i64,
    reporter: &Reporter<'_>,
) -> Result<RevertOutcome> {
    let mut worker = Worker {
        caller,
        reporter,
        preparing: None,
        opened: None,
    };
    let mut event = RevertEvent::Begun;
    loop {
        let stepping = (revert, reporter.id.to_owned());
        let action = crate::client::operations::step_revert(caller.paths, stepping, event).await?;
        event = match step_of(&action) {
            Some(step) => (worker.take(action).await).unwrap_or_else(|error| RevertEvent::Failed {
                step,
                message: format!("{error:#}"),
            }),
            None => return worker.ended(action).await,
        };
    }
}

/// A revert's worker, with what its earlier steps left for the later ones.
struct Worker<'a> {
    caller: Caller<'a>,
    reporter: &'a Reporter<'a>,
    /// The preparation the workspace's creation started, which the next
    /// step follows.
    preparing: Option<Preparing<'a, CommandPaths>>,
    /// What the PR opening returned, which the revert ends with.
    opened: Option<OpenOutcome>,
}

impl<'a> Worker<'a> {
    /// Take `action`, a step the daemon recorded, and report what it did.
    async fn take(&mut self, action: RevertAction) -> Result<RevertEvent> {
        match action {
            RevertAction::Ask { space, pr, options } => self.ask(space, pr.into(), options).await,
            RevertAction::Create {
                parent,
                repository,
                name,
                base,
            } => {
                self.create(revert_workspace(parent, repository, name, &base))
                    .await
            }
            RevertAction::Prepare { workspace } => self.prepare(&workspace).await,
            RevertAction::Revert {
                workspace,
                pr,
                message,
                start,
            } => {
                self.revert_merge(&workspace, pr.into(), (message, start))
                    .await
            }
            RevertAction::Open { workspace, options } => self.open(&workspace, options).await,
            RevertAction::Finish { workspace } => self.finish(&workspace).await,
            RevertAction::Remove { workspace } => self.remove(&workspace).await,
            RevertAction::End(_) => Err(anyhow!("a revert that ended takes no step")),
        }
    }

    async fn ask(
        &mut self,
        space: SpaceId,
        pr: crate::forge::items::reference::ItemInput,
        options: crate::forge::items::create::PullOptions,
    ) -> Result<RevertEvent> {
        let paths = self.caller.paths;
        let asking = crate::client::items::revert_pull(SpaceSelector::Id(space), Some(pr), options);
        self.opened(asking.send(paths).await?)
    }

    async fn create(&mut self, new: NewWorkspace) -> Result<RevertEvent> {
        let env = crate::env::without_secrets(self.caller.env);
        let preparing = preparation::create(self.caller.paths, new, env).await?;
        let workspace = preparing.workspace().id.clone();
        self.preparing = Some(preparing);
        Ok(RevertEvent::Created { workspace })
    }

    /// Follow the preparation the creation started, or start one where a
    /// worker before this one started it, and report the HEAD setup left.
    /// A cancel stops the preparation, whose end this still waits for.
    async fn prepare(&mut self, id: &SpaceId) -> Result<RevertEvent> {
        let paths = self.caller.paths;
        let preparing = match self.preparing.take() {
            Some(preparing) if preparing.workspace().id == *id => preparing,
            _ => {
                let workspace = inspect(paths, id).await?;
                let steps = Preparation {
                    setup: true,
                    post_setup: true,
                    ..Default::default()
                };
                let env = crate::env::without_secrets(self.caller.env);
                preparation::prepare(paths, &workspace, steps, env).await?
            }
        };
        let operation = preparing.operation().clone();
        let set_up = crate::preparation::set_up(self.caller, preparing);
        tokio::pin!(set_up);
        let workspace = tokio::select! {
            set_up = &mut set_up => set_up?,
            () = self.reporter.cancelled() => {
                cancel(paths, operation).await;
                set_up.await?
            }
        };
        let (start, _) = crate::git::head_and_branch(&workspace.path).await?;
        Ok(RevertEvent::Prepared { start })
    }

    async fn revert_merge(
        &mut self,
        id: &SpaceId,
        pr: crate::forge::items::reference::ItemInput,
        commit: (String, shoal_refs::CommitId),
    ) -> Result<RevertEvent> {
        let paths = self.caller.paths;
        let merged =
            crate::client::forge_reads::merged_pull(paths, SpaceSelector::id(id), Some(pr));
        let merged = merged.await?;
        crate::client::workspaces::revert_merge(paths, SpaceSelector::id(id), merged, commit)
            .await?;
        Ok(RevertEvent::Reverted)
    }

    async fn open(
        &mut self,
        id: &SpaceId,
        options: crate::forge::items::create::PullOptions,
    ) -> Result<RevertEvent> {
        let workspace = SpaceSelector::id(id);
        let opening =
            super::open_pull::push_and_open(self.caller, workspace, options, self.reporter);
        self.opened(opening.await?)
    }

    fn opened(&mut self, outcome: OpenOutcome) -> Result<RevertEvent> {
        self.opened = Some(outcome.clone());
        Ok(RevertEvent::Opened { outcome })
    }

    /// Mark the workspace done, so cleanup removes it once its PR merges.
    async fn finish(&mut self, id: &SpaceId) -> Result<RevertEvent> {
        let done = shoal_protocol::assignments::Done {
            cleanup: true,
            ..Default::default()
        };
        let marking = crate::client::assignments::mark_done(SpaceSelector::id(id), done);
        marking.send(self.caller.paths).await?;
        Ok(RevertEvent::Finished)
    }

    /// Remove the workspace, unless a worker before this one removed it.
    async fn remove(&mut self, id: &SpaceId) -> Result<RevertEvent> {
        let (paths, space) = (self.caller.paths, SpaceSelector::id(id));
        if crate::client::spaces::present_space(paths, &space, Question::Control)
            .await?
            .is_some()
        {
            crate::client::removal::remove(paths, space, UnsavedWork::All).await?;
        }
        Ok(RevertEvent::Removed)
    }

    /// What the operation ends with, as the daemon's `action` ended the
    /// revert.
    async fn ended(&mut self, action: RevertAction) -> Result<RevertOutcome> {
        let (workspace, warning) = match action {
            RevertAction::End(RevertEnd::Failed { message }) => return Err(anyhow!(message)),
            RevertAction::End(RevertEnd::Opened { workspace, warning }) => (workspace, warning),
            action => return Err(anyhow!("the revert has a step left: {action:?}")),
        };
        let workspace = match workspace {
            Some(id) => Some(Box::new(inspect(self.caller.paths, &id).await?)),
            None => None,
        };
        Ok(RevertOutcome {
            outcome: self.opened.take(),
            workspace,
            warning,
        })
    }
}

/// The revert's workspace: `name`, on the branch of that name exactly,
/// below `parent`, from `base` as `origin` has it.
fn revert_workspace(
    parent: SpaceId,
    repository: RepositoryId,
    name: String,
    base: &BranchName,
) -> NewWorkspace {
    NewWorkspace {
        base: Some(format!("origin/{base}")),
        parent: Some(SpaceSelector::Id(parent)),
        ..NewWorkspace::new(Selector::Id(repository), WorkspaceStart::Typed(name))
    }
}

/// The step `action` takes, which its failure reports; none once the
/// revert ended.
fn step_of(action: &RevertAction) -> Option<RevertStep> {
    Some(match action {
        RevertAction::Ask { .. } => RevertStep::Ask,
        RevertAction::Create { .. } => RevertStep::Create,
        RevertAction::Prepare { .. } => RevertStep::Prepare,
        RevertAction::Revert { .. } => RevertStep::Revert,
        RevertAction::Open { .. } => RevertStep::Open,
        RevertAction::Finish { .. } => RevertStep::Finish,
        RevertAction::Remove { .. } => RevertStep::Remove,
        RevertAction::End(_) => return None,
    })
}

async fn inspect(paths: &CommandPaths, id: &SpaceId) -> Result<Workspace> {
    let inspecting = crate::client::workspaces::inspect(SpaceSelector::id(id));
    Ok(inspecting.send(paths).await?.workspace)
}

/// Cancel the preparation `operation`; one that already ended needs none.
async fn cancel(paths: &CommandPaths, operation: OperationRef) {
    if let Err(error) = crate::client::operations::cancel(paths, operation).await {
        eprintln!("warning: the revert workspace's setup was not cancelled: {error:#}");
    }
}
