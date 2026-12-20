use anyhow::{Context, Result, bail};
use shoal_daemon_base::operations::supervision::{Binding, RecordedStep};
use shoal_protocol::protocol::operations::unmerge::UnmergeStepped;
use shoal_refs::CommitId;
use shoal_store::operations::OperationId;

use super::decide::{Decision, Event, Next, Took};
use super::operation::{self, Applied, Unmerging};
use super::record::UnmergeState;
use crate::{Spaces, daemon::Daemon, git, model::UnmergePlan, repository::Selector};

impl Spaces {
    /// Take the step the unmerge that the worker `worker` carries out
    /// stands at, record how it went, and answer whether the unmerge goes
    /// on. Refuses a worker that a replacement took over from.
    pub async fn step_unmerge(&self, daemon: &dyn Daemon, worker: &str) -> Result<UnmergeStepped> {
        let (unmerging, binding) = operation::of_worker(&self.store.state(), worker)?;
        let id = unmerging.id;
        let (taken, applied) = self.record_unmerge_event(id, &binding, None).await?;
        let unmerging = match applied {
            Applied::Stands(unmerging) => *unmerging,
            ended => return self.finish_unmerge_step(daemon, &binding, ended).await,
        };
        let took = self.take_unmerge_step(daemon, &unmerging).await;
        let (reported, applied) = self.record_unmerge_event(id, &binding, Some(took)).await?;
        if let Applied::Stands(_) = applied {
            if advanced(&taken) || advanced(&reported) {
                (self.operations).recorded_step(&binding, RecordedStep::Advanced)?;
            }
            return Ok(UnmergeStepped::GoesOn);
        }
        self.finish_unmerge_step(daemon, &binding, applied).await
    }

    /// Cancel the unmerge that callers follow as the operation `operation`,
    /// which ends it until the default branch moves; `None` when no
    /// unmerge is followed as it. Whether its worker is interrupted
    /// otherwise.
    pub async fn cancel_unmerge(&self, operation: &str) -> Result<Option<bool>> {
        let operation = operation.to_owned();
        (self.store)
            .write(move |tx| operation::cancel(tx, &operation))
            .await
    }

    /// Record what a worker's request for a step, or with `took` how the
    /// step went, changes of the unmerge `id`.
    async fn record_unmerge_event(
        &self,
        id: OperationId,
        binding: &Binding,
        took: Option<Took>,
    ) -> Result<(Decision, Applied)> {
        let binding = binding.clone();
        (self.store)
            .write(move |tx| {
                let event = match &took {
                    Some(took) => Event::Took(took),
                    None => Event::Take,
                };
                operation::step(tx, id, &binding, &event)
            })
            .await
    }

    async fn finish_unmerge_step(
        &self,
        daemon: &dyn Daemon,
        binding: &Binding,
        ended: Applied,
    ) -> Result<UnmergeStepped> {
        let Applied::Ended {
            record,
            workspace,
            ending,
        } = ended
        else {
            bail!("the unmerge of worker {} has not ended", binding.worker);
        };
        let ended = self.end_unmerge(daemon, workspace, &record, ending).await;
        (self.operations).recorded_step(binding, RecordedStep::Finished(ended))?;
        Ok(UnmergeStepped::Ended)
    }

    /// Take the step `unmerging` stands at under the repository's Git
    /// gate. A failure is the step's.
    async fn take_unmerge_step(&self, daemon: &dyn Daemon, unmerging: &Unmerging) -> Took {
        match self.unmerge_step_effect(daemon, unmerging).await {
            Ok(took) => took,
            Err(error) => Took::Failed {
                message: format!("{error:#}"),
            },
        }
    }

    async fn unmerge_step_effect(
        &self,
        daemon: &dyn Daemon,
        unmerging: &Unmerging,
    ) -> Result<Took> {
        let plan = self.unmerge_plan(daemon, unmerging).await?;
        let _git = self.gates.lock_git(&plan.repo.id).await;
        Ok(match unmerging.state {
            UnmergeState::Starting => bail!("the unmerge has yet to take a step"),
            UnmergeState::Replaying => {
                let (target, replayed) = git::unmerge::replay_unmerge(&plan).await?;
                Took::Replayed { target, replayed }
            }
            UnmergeState::Moving => {
                let target = (unmerging.record.target.as_ref())
                    .context("the unmerge has nothing to move the default branch to")?;
                self.move_default_branch(&plan, target).await?;
                Took::Moved
            }
            UnmergeState::Finishing => {
                git::unmerge::recreate_branch(&plan).await?;
                Took::Finished
            }
        })
    }

    /// Move the default branch of `plan` to `target`, unless a move cut
    /// off after its effect left it there, and rewrite the merge records
    /// to match while the caller still holds the Git gate, so that no merge
    /// in between changes what they read.
    async fn move_default_branch(&self, plan: &UnmergePlan, target: &CommitId) -> Result<()> {
        let default = &plan.default_branch;
        let now = git::status::local_branch_commit(&plan.repo.path, default).await?;
        if now.as_ref() != Some(target) {
            git::unmerge::undo_merge(plan, target).await?;
        }
        self.update_unmerged_records(plan, target).await;
        Ok(())
    }

    /// The plan the Git steps of `unmerging` take, with its workspace and
    /// repository as they are recorded now.
    async fn unmerge_plan(
        &self,
        daemon: &dyn Daemon,
        unmerging: &Unmerging,
    ) -> Result<UnmergePlan> {
        let workspace = self.workspace_by_id(&unmerging.workspace).await?;
        let planned = &unmerging.record.planned;
        let repositories = daemon.repositories();
        let repo = repositories.repository(Selector::from(&planned.repository_id));
        Ok(planned.plan(workspace, repo.await?))
    }

    /// Where the default branch of `unmerging` stands now, read under the
    /// repository's Git gate; none once the branch is gone.
    pub(super) async fn unmerge_default_commit(
        &self,
        daemon: &dyn Daemon,
        unmerging: &Unmerging,
    ) -> Result<Option<CommitId>> {
        let planned = &unmerging.record.planned;
        let repositories = daemon.repositories();
        let repo = repositories.repository(Selector::from(&planned.repository_id));
        let repo = repo.await?;
        let _git = self.gates.lock_git(&repo.id).await;
        git::status::local_branch_commit(&repo.path, &planned.default_branch).await
    }
}

fn advanced(decision: &Decision) -> bool {
    matches!(decision.next, Next::Move(_))
}

#[cfg(test)]
mod tests;
