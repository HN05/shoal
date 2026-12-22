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

    pub async fn task(&self, id: &SpaceId) -> Result<Option<SpaceTask>> {
        Ok(task(&self.store.state(), id).flatten())
    }
}

pub struct TaskSpace {
    id: SpaceId,
    scope_token: ScopeToken,
    store: Store,
}

impl TaskSpace {
    pub fn id(&self) -> &SpaceId {
        &self.id
    }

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

pub fn remove_job_space(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    match decide::job_removal(task(&tx.state(), id)) {
        decide::Removal::Remove => remove(tx, id),
        decide::Removal::Gone => Ok(()),
    }
}

pub(crate) fn take_for_workspace(tx: &Write<'_>, id: &SpaceId) -> Result<SpaceNumber> {
    decide::taking(task(&tx.state(), id), id)?;
    crate::spaces::records::update_space(tx, id, |row| row.task = None);
    crate::spaces::record::update(tx, id, |stored| stored.hidden = false)?;
    let named = shoal_store::spaces::named(&tx.state(), id);
    (named.and_then(|named| named.number))
        .ok_or_else(|| anyhow::anyhow!("space {id} has no number"))
}

pub fn show_running_job(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    decide::taking(task(&tx.state(), id), id)?;
    crate::spaces::record::update(tx, id, |stored| stored.hidden = false)?;
    Ok(())
}

pub fn hide_waiting_job(tx: &Write<'_>, records: &dyn Records, id: &SpaceId) -> Result<()> {
    records.leases().release_ports_and_permits(tx, id);
    crate::spaces::record::update(tx, id, |stored| stored.hidden = true)?;
    Ok(())
}

pub(crate) fn return_to_task(tx: &Write<'_>, id: &SpaceId, task: SpaceTask) -> Result<()> {
    set_task(tx, id, task)?;
    crate::spaces::record::update(tx, id, |stored| stored.hidden = true)?;
    Ok(())
}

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
            labels: &Default::default(),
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

pub(crate) fn task(state: &State, id: &SpaceId) -> Option<Option<SpaceTask>> {
    shoal_store::spaces::space(state, id).map(|space| space.task)
}

pub(crate) fn with_task_among(state: &State, among: &Among) -> HashSet<SpaceId> {
    (among.ids().iter())
        .filter(|id| task(state, id).flatten().is_some())
        .cloned()
        .collect()
}

fn tasks(state: &State) -> Vec<(SpaceId, Option<SpaceTask>)> {
    (shoal_store::spaces::space_rows(state))
        .map(|space| (space.id.clone(), space.task))
        .collect()
}

fn remove(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    records::remove(tx, id)?;
    Ok(())
}

#[cfg(test)]
mod tests;
