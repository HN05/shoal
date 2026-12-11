//! The spaces the daemon records for its own tasks, such as a waiting seed
//! build, so each task has a number while it waits or runs, as
//! [Task spaces](../../../docs/design/spaces.md#task-spaces) says.
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use shoal_ids::{
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{
    scope_tokens::ScopeToken,
    space_names::{SpaceName, SpaceSelector},
};
use shoal_store::among::Among;
use shoal_store::{Read, Store, Write};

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
    /// names, such as a waiting CI job's.
    pub async fn remove_leftover_tasks(&self, queued: HashSet<SpaceId>) -> Result<()> {
        self.store
            .write(move |tx| {
                for id in decide::leftovers(tasks(&tx.read())?, &queued) {
                    remove(tx, &id)?;
                }
                Ok(())
            })
            .await
    }

    /// The task of the space `id`, while it is a task's.
    pub async fn task(&self, id: &SpaceId) -> Result<Option<SpaceTask>> {
        let id = id.clone();
        let recorded = self.store.read(move |db| task(db, &id)).await?;
        Ok(recorded.flatten())
    }

    /// The task of the space `selector` names, with its number, while it is
    /// a task's.
    pub async fn task_of(
        &self,
        selector: &SpaceSelector,
    ) -> Result<Option<(SpaceNumber, SpaceTask)>> {
        let selector = selector.clone();
        self.store
            .read(move |db| {
                let found = crate::spaces::selection::found(db, &selector)?;
                Ok(found.and_then(|found| Some((found.number, found.task?))))
            })
            .await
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
            move |tx| match decide::removal(task(&tx.read(), &id)?, &id)? {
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
    match decide::job_removal(task(&tx.read(), id)?) {
        decide::Removal::Remove => remove(tx, id),
        decide::Removal::Gone => Ok(()),
    }
}

/// Take the CI job's task space `id` for the job's workspace, which the same
/// transaction records under its ID. The space keeps its number, name and
/// parent, and shows as the workspace it now is. Returns its number.
pub(crate) fn take_for_workspace(tx: &Write<'_>, id: &SpaceId) -> Result<SpaceNumber> {
    decide::taking(task(&tx.read(), id)?, id)?;
    tx.execute("UPDATE spaces SET task=NULL WHERE id=?1", [id])?;
    crate::spaces::records::put_records(tx, id)?;
    crate::spaces::record::update(tx, id, |stored| stored.hidden = false)?;
    let named = shoal_store::spaces::named(&tx.read(), id)?;
    (named.and_then(|named| named.number))
        .ok_or_else(|| anyhow::anyhow!("space {id} has no number"))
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
    crate::tree::set_parent(tx, id, Some(&parent))?;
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
            disposable: true,
            hidden: true,
        },
    )?;
    set_task(tx, id, task)
}

fn set_task(tx: &Write<'_>, id: &SpaceId, task: SpaceTask) -> Result<()> {
    tx.execute("UPDATE spaces SET task=?2 WHERE id=?1", params![id, task])?;
    crate::spaces::records::put_records(tx, id)
}

/// The task of the space `id`: none for a space that is gone, and an
/// empty one for a space of no task.
pub(crate) fn task(db: &Read<'_>, id: &SpaceId) -> Result<Option<Option<SpaceTask>>> {
    Ok(db
        .query_row("SELECT task FROM spaces WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?)
}

/// The spaces `among` covers that are a task's.
pub(crate) fn with_task_among(db: &Read<'_>, among: &Among) -> Result<HashSet<SpaceId>> {
    let sql = format!(
        "SELECT id FROM spaces WHERE task IS NOT NULL AND {}",
        Among::condition("id")
    );
    Ok(db
        .prepare_cached(&sql)?
        .query_map([among], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Every space with the task it has, if any.
fn tasks(db: &Read<'_>) -> Result<Vec<(SpaceId, Option<SpaceTask>)>> {
    Ok(db
        .prepare("SELECT id,task FROM spaces")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Deletes the space with what the tables of spaces hold for it. It has no
/// worktree, agent or children, and its removal keeps nothing to restore.
fn remove(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    records::remove(tx, id)?;
    Ok(())
}

#[cfg(test)]
mod tests;
