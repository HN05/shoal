//! The spaces the daemon records for its own tasks, such as a waiting seed
//! build, so each task has a number while it waits or runs, as
//! [Task spaces](../../../docs/design/spaces.md#task-spaces) says.
use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::{
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{scope_tokens::ScopeToken, space_names::SpaceName};
use shoal_store::among::Among;
use shoal_store::{State, Store, Write};

use crate::{Spaces, daemon::Records, log, model::SpaceTask, spaces::records, store};

mod decide;

impl Spaces {
    /// Record a space for `task` in `repository`, numbered as any space is,
    /// below the system space as the machine's own work, with the scope
    /// token the task's processes act with. The space, and so the token,
    /// lasts until the returned value drops.
    pub async fn record_task(
        &self,
        repository: &RepositoryId,
        task: SpaceTask,
    ) -> Result<TaskSpace> {
        let (repository, records) = (repository.clone(), self.records.clone());
        let (id, scope_token) = self
            .store
            .write(move |tx| {
                let removing = store::repository_removing(&tx.state(), &repository);
                decide::recording(removing)?;
                let name = SpaceName::derive(task.label(), task.label());
                let id = SpaceId::generate();
                record(
                    tx,
                    &*records,
                    &repository,
                    task,
                    (&id, &name, SpaceNumber::default()),
                )?;
                let token = crate::scope::tokens::issue(tx, &id)?;
                Ok((id, token))
            })
            .await?;
        Ok(TaskSpace {
            id,
            scope_token,
            store: self.store.clone(),
        })
    }

    /// Remove the spaces the tasks of an earlier daemon left, which ended
    /// with it, apart from those among `queued` that a queue entry still
    /// names, such as a waiting CI job's, and those a claimed CI job runs
    /// in.
    pub async fn remove_leftover_tasks(&self, queued: HashSet<SpaceId>) -> Result<()> {
        let records = self.records.clone();
        self.store
            .write(move |tx| {
                let state = tx.state();
                let claimed = records.jobs().claimed_spaces(&state);
                for id in decide::leftovers(tasks(&state), &queued, &claimed) {
                    remove(tx, &id)?;
                }
                Ok(())
            })
            .await
    }

    /// The task of the space `id`, while it is a task's.
    pub async fn task(&self, id: &SpaceId) -> Result<Option<SpaceTask>> {
        Ok(task(&self.store.state(), id).flatten())
    }
}

/// The space recorded for a task, which goes when this drops: when the
/// task ends, fails, is stopped or is cancelled.
pub struct TaskSpace {
    id: SpaceId,
    scope_token: ScopeToken,
    store: Store,
}

impl TaskSpace {
    pub fn id(&self) -> &SpaceId {
        &self.id
    }

    /// The token the task's processes act with, as the space; the system
    /// space above it denies them every permission.
    pub fn scope_token(&self) -> &ScopeToken {
        &self.scope_token
    }
}

impl Drop for TaskSpace {
    /// Outside a runtime the space stays for the next start's sweep.
    fn drop(&mut self) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let (id, store) = (self.id.clone(), self.store.clone());
        runtime.spawn(async move {
            if let Err(error) = remove_task(&store, &id).await {
                log!("task space {id} not removed: {error:#}");
            }
        });
    }
}

/// Remove the space `id` recorded for a task, which frees its number. A
/// space that is gone already is left alone.
async fn remove_task(store: &Store, id: &SpaceId) -> Result<()> {
    let id = id.clone();
    store
        .write(
            move |tx| match decide::removal(task(&tx.state(), &id), &id)? {
                decide::Removal::Remove => remove(tx, &id),
                decide::Removal::Gone => Ok(()),
            },
        )
        .await
}

/// Record a space for a waiting CI job of `repository`, named `name`, in
/// the transaction that queues the job, whose entry names the space. It
/// goes with [`remove_job_space`], unless the job's claim takes it for the
/// job's workspace.
pub fn record_job_space(
    tx: &Write<'_>,
    records: &dyn Records,
    repository: &RepositoryId,
    name: &SpaceName,
) -> Result<SpaceId> {
    let removing = store::repository_removing(&tx.state(), repository);
    decide::recording(removing)?;
    let id = SpaceId::generate();
    record(
        tx,
        records,
        repository,
        SpaceTask::CiJob,
        (&id, name, SpaceNumber::default()),
    )?;
    Ok(id)
}

/// Record the space `id`, numbered `number`, for a CI job of `repository`
/// this machine claimed from the hub's pool, which kept the space's ID and
/// number while the job waited there, as [`record_job_space`] records a
/// job's space.
pub fn record_pooled_job_space(
    tx: &Write<'_>,
    records: &dyn Records,
    repository: &RepositoryId,
    (id, name, number): (&SpaceId, &SpaceName, SpaceNumber),
) -> Result<()> {
    let removing = store::repository_removing(&tx.state(), repository);
    decide::recording(removing)?;
    record(
        tx,
        records,
        repository,
        SpaceTask::CiJob,
        (id, name, number),
    )
}

/// Remove the space of a CI job that left the queue unclaimed, which frees
/// its number. A space that is gone, or that a claim took for the job's
/// workspace, stays as it is.
pub fn remove_job_space(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    match decide::job_removal(task(&tx.state(), id)) {
        decide::Removal::Remove => remove(tx, id),
        decide::Removal::Gone => Ok(()),
    }
}

/// Take the CI job's task space `id` for the job's workspace, which the same
/// transaction records under its ID. The space keeps its number, name and
/// parent, and shows as the workspace it now is. Returns its number.
pub(crate) fn take_for_workspace(tx: &Write<'_>, id: &SpaceId) -> Result<SpaceNumber> {
    decide::taking(task(&tx.state(), id), id)?;
    crate::spaces::records::update_space(tx, id, |row| row.task = None);
    crate::spaces::record::update(tx, id, |stored| stored.hidden = false)?;
    let named = shoal_store::spaces::named(&tx.state(), id);
    (named.and_then(|named| named.number))
        .ok_or_else(|| anyhow::anyhow!("space {id} has no number"))
}

/// Show the CI job's task space `id`, which its claim runs the job in
/// without a worktree. Lists then show it below the space its run is for,
/// as they show a job's workspace.
pub fn show_running_job(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    decide::taking(task(&tx.state(), id), id)?;
    crate::spaces::record::update(tx, id, |stored| stored.hidden = false)?;
    Ok(())
}

/// Hide the CI job's task space `id` again, where the job waits once its
/// claim gave way before the job started, without the permit the claim took.
pub fn hide_waiting_job(tx: &Write<'_>, records: &dyn Records, id: &SpaceId) -> Result<()> {
    records.leases().release_ports_and_permits(tx, id);
    crate::spaces::record::update(tx, id, |stored| stored.hidden = true)?;
    Ok(())
}

/// Give the job workspace `id`, whose worktree and workspace record are
/// gone, back to its task as the space it waited in.
pub(crate) fn return_to_task(tx: &Write<'_>, id: &SpaceId, task: SpaceTask) -> Result<()> {
    set_task(tx, id, task)?;
    crate::spaces::record::update(tx, id, |stored| stored.hidden = true)?;
    Ok(())
}

/// Record the space `id` for `task` in `repository`, named `name`, under
/// `number`, or numbered as any space is for 0, below the system space as
/// the machine's own work.
fn record(
    tx: &Write<'_>,
    records: &dyn Records,
    repository: &RepositoryId,
    task: SpaceTask,
    (id, name, number): (&SpaceId, &SpaceName, SpaceNumber),
) -> Result<()> {
    // Recorded first, so the space's creation names it.
    let parent = crate::machine_work::MachineWork::from(task).parent();
    let parent = crate::tree::Parent::by_id(parent);
    crate::tree::set_parent(tx, id, &parent)?;
    records::record(
        tx,
        records,
        &records::NewSpace {
            id,
            repository_id: Some(repository),
            name,
            number,
            mode: None,
            narrowing: &Default::default(),
            created_at: crate::time::UnixTime::now(),
            root_dir: None,
            worktree: None,
            disposable: true,
            hidden: true,
        },
    )?;
    set_task(tx, id, task)
}

fn set_task(tx: &Write<'_>, id: &SpaceId, task: SpaceTask) -> Result<()> {
    crate::spaces::records::update_space(tx, id, |row| row.task = Some(task));
    Ok(())
}

/// The task of the space `id`: none for a space that is gone, and an
/// empty one for a space of no task.
pub(crate) fn task(state: &State, id: &SpaceId) -> Option<Option<SpaceTask>> {
    shoal_store::spaces::space(state, id).map(|space| space.task)
}

/// The spaces `among` covers that are a task's.
pub(crate) fn with_task_among(state: &State, among: &Among) -> HashSet<SpaceId> {
    (among.ids().iter())
        .filter(|id| task(state, id).flatten().is_some())
        .cloned()
        .collect()
}

/// Every space with the task it has, if any.
fn tasks(state: &State) -> Vec<(SpaceId, Option<SpaceTask>)> {
    (shoal_store::spaces::space_rows(state))
        .map(|space| (space.id.clone(), space.task))
        .collect()
}

/// Deletes the space with what the tables of spaces hold for it. It has no
/// worktree, agent or children, and its removal keeps nothing to restore.
fn remove(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    records::remove(tx, id)?;
    Ok(())
}

#[cfg(test)]
mod tests;
