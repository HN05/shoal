//! Every joined machine's agent queue as one listing, which reads each
//! other machine's through the hub.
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

/// How long the hub has to name the other machines, and each of them to
/// answer for its queue, before the listing goes on without them, so one
/// slow machine holds up no listing.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);

/// What another machine answered for its queue, or why it did not.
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
            let here = self.visible_queue(daemon).await?;
            let running = daemon.queue().running_builds().await?;
            return Ok(Queues {
                running,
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
        Ok(queues)
    }

    /// The entries `caller` sees in every joined machine's queue: this
    /// machine's first, then each other machine's, which that machine
    /// lists for `caller`.
    pub async fn queues_everywhere(&self, daemon: &dyn Daemon, caller: &Caller) -> Result<Queues> {
        let running = daemon.queue().running_builds().await?;
        let here = self.visible_queue(daemon).await?;
        let queues = with_others(daemon, caller, here).await;
        Ok(Queues { running, ..queues })
    }
}

/// This machine's entries `here`, then each other machine's, which that
/// machine lists for `caller`, and the starts in the hub's pool.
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

/// The hub's machines with the repositories each registers, none on a
/// machine in no hub, or why the hub does not name them within
/// [`ANSWER_WITHIN`].
async fn hub_view(daemon: &dyn Daemon) -> Result<Option<HubView>, String> {
    match tokio::time::timeout(ANSWER_WITHIN, daemon.hub().repositories_view()).await {
        Ok(view) => view.map_err(|error| format!("{error:#}")),
        Err(_) => Err(format!(
            "the hub did not answer within {} seconds",
            ANSWER_WITHIN.as_secs()
        )),
    }
}

/// The queue `member` lists for `caller`, asked through the hub, or why it
/// does not answer within [`ANSWER_WITHIN`].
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

/// The starts of `pooled` that wait for a machine, as the queue lists them:
/// a stopped one waits for a resume, as a stopped agent does.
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

/// This machine, as the hub lists it in `view`.
fn own_machine(view: &HubView) -> Option<Machine> {
    (view.directory.machines.iter())
        .find(|member| member.id == view.machine)
        .map(Machine::from)
}

/// This machine's entries `here`, `error` saying why the hub could not
/// name the other machines.
fn without_hub(here: Vec<QueueEntry>, error: String) -> Queues {
    Queues {
        hub_unreachable: Some(error),
        ..listing(here, None, Vec::new(), &[])
    }
}

/// This machine's entries `here`, on the machine `own` when it is in a hub,
/// then each other machine's answer, naming each entry's repository by
/// what that machine registers in `repositories`.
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

/// `entry` of the queue of `member`, with its repository as `member`
/// registers it among `repositories`.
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

/// The repository `member` registers as `id`, as every machine tells it.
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
