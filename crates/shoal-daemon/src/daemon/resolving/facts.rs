use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_protocol::hub::directory::{HubView, Listed, ListedRepository, RepositoryOrigin};
use shoal_protocol::list_status::ListStatus;
use shoal_protocol::model::{ItemRole, QueueEntry, Relation, Repository, RunningBuild, Space};
use shoal_protocol::progress::{Progress, RecordedBlocker};
use shoal_resolver::daemon::{
    FoundRepository, RegisteredRepository, Reported, SpaceFacts, TaskFacts,
};

pub(super) fn here(
    state: &shoal_store::State,
    space: &Space,
    machine: &MemberId,
    repositories: &[Repository],
) -> Option<SpaceFacts> {
    let parent = shoal_store::parent_records::link(state, &space.id)?
        .parent_id
        .clone();
    let repository = (space.repository_id())
        .and_then(|id| repositories.iter().find(|repository| &repository.id == id));
    let branch = (space.space_ref().worktree).and_then(|worktree| worktree.branch);
    let links = (space.links.relations().into_iter())
        .map(|(relation, item)| (relation, item.url))
        .collect();
    Some(SpaceFacts {
        labels: space.labels.clone(),
        id: space.id.clone(),
        number: space.number,
        name: space.name.clone(),
        parent,
        machine: Some(machine.clone()),
        repository: repository.map(|repository| repository.number),
        branch: branch.map(|branch| branch.to_string()),
        state: Some(space.space_state.clone()),
        status: ListStatus::of(space),
        links,
        worktree: space.worktree().is_some(),
        mode: space.mode.clone(),
        priority: shoal_spaces::spaces::priority::current(state, &space.id),
        agent: space.agent.clone(),
        blockers: blockers(space.progress.as_ref()),
        reported: None,
    })
}

pub(super) fn task_here(
    space: &Space,
    queued: &[QueueEntry],
    running: &[RunningBuild],
) -> Option<TaskFacts> {
    Some(TaskFacts {
        id: space.id.clone(),
        name: space.name.clone(),
        task: space.task()?,
        status: ListStatus::of_queued_or_running(space, queued, running),
    })
}

pub(super) fn task_elsewhere(listed: &Listed) -> Option<TaskFacts> {
    let space = &listed.space;
    Some(TaskFacts {
        id: space.id.clone(),
        name: space.name.clone(),
        task: space.task?,
        status: space.status,
    })
}

pub(super) fn listed(view: &HubView) -> Vec<SpaceFacts> {
    let repositories = &view.directory.repositories;
    let directory = view.directory.spaces.iter().chain(&view.directory.pooled);
    (directory.filter(|listed| !listed.space.hidden))
        .map(|space| elsewhere(space, repositories))
        .collect()
}

pub(super) fn elsewhere(listed: &Listed, repositories: &[ListedRepository]) -> SpaceFacts {
    let space = &listed.space;
    let repository = (space.repository.as_ref()).and_then(|origin| numbered(origin, repositories));
    let branch = (space.worktree.as_ref()).and_then(|worktree| worktree.branch.as_ref());
    let links = (space.items.iter())
        .map(|item| {
            let relation = match item.role {
                ItemRole::Assigned => Relation::Assigned,
                ItemRole::Opened => Relation::Opened,
            };
            (relation, item.url.clone())
        })
        .collect();
    SpaceFacts {
        labels: space.labels.clone(),
        id: space.id.clone(),
        number: space.number,
        name: space.name.clone(),
        parent: space.parent.clone(),
        machine: Some(listed.machine.clone()),
        repository,
        branch: branch.map(|branch| branch.to_string()),
        state: space.space_state.clone(),
        status: space.status,
        links,
        worktree: space.worktree.is_some(),
        mode: space.mode.clone(),
        priority: space.priority.unwrap_or_default(),
        agent: space.running.clone(),
        blockers: blockers(space.progress.as_ref()),
        reported: Some(Reported {
            threads: space.threads.clone(),
            approvals: space.approvals.clone(),
        }),
    }
}

fn blockers(progress: Option<&Progress>) -> Vec<RecordedBlocker> {
    let all = progress.into_iter().flat_map(Progress::all_blockers);
    all.map(|(_, blocker)| blocker.clone()).collect()
}

fn numbered(
    origin: &RepositoryOrigin,
    repositories: &[ListedRepository],
) -> Option<RepositoryNumber> {
    let key = origin.origin.as_ref()?;
    let found = (repositories.iter())
        .find(|listed| listed.repository.repository.origin.as_ref() == Some(key))?;
    Some(found.repository.number)
}

pub(super) fn registered(
    local: Vec<(Repository, Option<String>)>,
    own: &MemberId,
    listed: &[ListedRepository],
) -> Vec<RegisteredRepository> {
    let mut registered: Vec<RegisteredRepository> = (local.into_iter())
        .map(|(repository, origin)| RegisteredRepository {
            repository: FoundRepository {
                name: repository.display_name().to_owned(),
                id: repository.id,
                number: repository.number,
            },
            origin,
            machines: vec![own.clone()],
            here: true,
        })
        .collect();
    for listed in listed {
        let number = listed.repository.number;
        let found = (registered.iter_mut()).find(|known| known.repository.number == number);
        match found {
            Some(known) if !known.machines.contains(&listed.machine) => {
                known.machines.push(listed.machine.clone());
            }
            Some(_) => {}
            None => registered.push(RegisteredRepository {
                repository: FoundRepository {
                    id: listed.repository.id.clone(),
                    number,
                    name: listed.repository.repository.name.clone(),
                },
                origin: listed.repository.repository.url.clone(),
                machines: vec![listed.machine.clone()],
                here: false,
            }),
        }
    }
    registered
}

#[cfg(test)]
mod tests;
