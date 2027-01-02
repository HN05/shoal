use std::time::Duration;

use anyhow::{Context as _, Result};
use futures_util::future::join_all;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::hub::{
    Location, Machine, Member,
    directory::{HubView, Listed, ListedRepository, RepositoryOrigin},
};
use shoal_protocol::list_status::ListStatus;
use shoal_protocol::model::{MachineEntry, PooledEntry, QueueEntry, Queues, UnreachableQueue};
use shoal_protocol::protocol::{Body, Operation, QueueMethod};

use crate::{Coordination, daemon::Daemon, scope::Caller, time::UnixTime};

/// One slow machine holds up no listing.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);

type Answer = Result<Vec<QueueEntry>, String>;

mod targets;

impl Coordination {
    pub async fn machine_queue(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        location: Location,
    ) -> Result<Queues> {
        let Location::Other(id) = location else {
            let here = self.listed_queue(daemon).await?;
            let running = daemon.queue().running_builds().await?;
            let bids = daemon.queue().pool_bids().await?;
            return Ok(Queues {
                running,
                bids,
                ..listing(here, None, Vec::new(), &[])
            });
        };
        let view = hub_view(daemon)
            .await
            .map_err(anyhow::Error::msg)?
            .context("this machine has no hub")?;
        let machine = view
            .directory
            .machine(&id)
            .with_context(|| format!("the hub lists no machine {id}"))?;
        let list = QueueMethod::ListMachineQueue(Location::Here);
        let parts = ask_queue(daemon, machine, caller, list)
            .await
            .map_err(anyhow::Error::msg)?;
        let mut queues = Queues::from_parts(parts);
        let repositories = &view.directory.repositories;
        queues.entries = queues
            .entries
            .into_iter()
            .map(|listed| elsewhere(machine, listed.entry, repositories))
            .collect();
        for build in &mut queues.running {
            build.elsewhere = true;
            build.repository = origin(machine, &build.repository_id, repositories);
        }
        for bid in &mut queues.bids {
            bid.elsewhere = true;
            bid.repository = (bid.repository_id.as_ref())
                .and_then(|repository| origin(machine, repository, repositories));
        }
        Ok(queues)
    }

    pub async fn queues_everywhere(&self, daemon: &dyn Daemon, caller: &Caller) -> Result<Queues> {
        let running = daemon.queue().running_builds().await?;
        let here = self.visible_queue(daemon).await?;
        // Before the other machines answer, which may outlast the bid that
        // holds an entry back.
        let bids = daemon.queue().pool_bids().await?;
        let queues = listed(with_others(daemon, caller, here).await);
        Ok(Queues {
            running,
            bids,
            ..queues
        })
    }

    /// This machine's entries that queue listings show.
    pub async fn listed_queue(&self, daemon: &dyn Daemon) -> Result<Vec<QueueEntry>> {
        let mut entries = self.visible_queue(daemon).await?;
        entries.retain(QueueEntry::listed);
        Ok(entries)
    }
}

/// `queues` with only the entries that listings show.
fn listed(mut queues: Queues) -> Queues {
    (queues.entries).retain(|listed| listed.entry.listed());
    queues
}

async fn with_others(daemon: &dyn Daemon, caller: &Caller, here: Vec<QueueEntry>) -> Queues {
    let view = match hub_view(daemon).await {
        Ok(view) => view,
        Err(error) => return without_hub(here, error),
    };
    let Some(view) = view else {
        return listing(here, None, Vec::new(), &[]);
    };
    let own = own_machine(&view);
    let others = (view.directory.machines.iter()).filter(|member| member.id != view.machine);
    let answers = join_all(
        others.map(|member| async { (member.clone(), other_queue(daemon, member, caller).await) }),
    );
    let answers = answers.await;
    let repositories = &view.directory.repositories;
    let mut queues = listing(here, own, answers, repositories);
    queues.pooled = pooled_entries(view.directory.pooled);
    queues
}

async fn hub_view(daemon: &dyn Daemon) -> Result<Option<HubView>, String> {
    match tokio::time::timeout(ANSWER_WITHIN, daemon.hub().repositories_view()).await {
        Ok(view) => view.map_err(|error| format!("{error:#}")),
        Err(_) => Err(format!(
            "the hub did not answer within {} seconds",
            ANSWER_WITHIN.as_secs()
        )),
    }
}

async fn other_queue(daemon: &dyn Daemon, member: &Member, caller: &Caller) -> Answer {
    ask_queue(daemon, member, caller, QueueMethod::ListQueue).await
}

async fn ask_queue<T: TryFrom<Body, Error = anyhow::Error>>(
    daemon: &dyn Daemon,
    member: &Member,
    caller: &Caller,
    method: QueueMethod,
) -> Result<T, String> {
    if !member.connected {
        return Err(member.offline(UnixTime::now()));
    }
    let list = Operation::Queue(method);
    let asked = daemon.relay().ask_machine(member, list, caller);
    match tokio::time::timeout(ANSWER_WITHIN, asked).await {
        Ok(body) => body
            .and_then(T::try_from)
            .map_err(|error| format!("{error:#}")),
        Err(_) => Err(format!(
            "machine {} did not answer within {} seconds",
            member.name,
            ANSWER_WITHIN.as_secs()
        )),
    }
}

fn pooled_entries(pooled: Vec<Listed>) -> Vec<PooledEntry> {
    (pooled.into_iter())
        .filter(|listed| listed.space.status != ListStatus::Stopped)
        .map(|listed| PooledEntry {
            blockers: listed
                .space
                .progress
                .map(|progress| progress.blockers)
                .unwrap_or_default(),
            id: listed.space.id,
            number: listed.space.number,
            name: listed.space.name,
            repository: listed.space.repository,
            task: listed.space.task,
        })
        .collect()
}

fn own_machine(view: &HubView) -> Option<Machine> {
    (view.directory.machines.iter())
        .find(|member| member.id == view.machine)
        .map(Machine::from)
}

fn without_hub(here: Vec<QueueEntry>, error: String) -> Queues {
    Queues {
        hub_unreachable: Some(error),
        ..listing(here, None, Vec::new(), &[])
    }
}

fn listing(
    here: Vec<QueueEntry>,
    own: Option<Machine>,
    others: Vec<(Member, Answer)>,
    repositories: &[ListedRepository],
) -> Queues {
    let mut queues = Queues {
        entries: (here.into_iter())
            .map(|entry| MachineEntry {
                machine: own.clone(),
                here: true,
                repository: None,
                entry,
            })
            .collect(),
        ..Queues::default()
    };
    for (member, answer) in others {
        match answer {
            Ok(entries) => (queues.entries)
                .extend((entries.into_iter()).map(|entry| elsewhere(&member, entry, repositories))),
            Err(error) => queues.unreachable.push(UnreachableQueue {
                machine: Machine::from(&member),
                error,
            }),
        }
    }
    queues
}

fn elsewhere(
    member: &Member,
    entry: QueueEntry,
    repositories: &[ListedRepository],
) -> MachineEntry {
    let repository = (entry.repository_id.as_ref()).and_then(|id| origin(member, id, repositories));
    MachineEntry {
        machine: Some(Machine::from(member)),
        here: false,
        repository,
        entry,
    }
}

fn origin(
    member: &Member,
    id: &RepositoryId,
    repositories: &[ListedRepository],
) -> Option<RepositoryOrigin> {
    (repositories.iter())
        .find(|listed| listed.machine == member.id && listed.repository.id == *id)
        .map(|listed| listed.repository.repository.clone())
}

#[cfg(test)]
mod tests;
