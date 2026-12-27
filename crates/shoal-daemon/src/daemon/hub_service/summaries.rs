use std::collections::{BTreeSet, HashMap, HashSet};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::executions::stopping::StopCandidates;
use shoal_hub::daemon::{SpaceFacts, Summaries};
use shoal_ids::{space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_protocol::{
    agent::Agent,
    model::{QueueEntry, RunningAgent, RunningBuild, Space},
    protocol::QueuedLaunches,
    subscriptions::changes::Affected,
};
use shoal_store::{
    Key, Read, State,
    kinds::Kind,
    repositories::RepositoryKind,
    space_records::SpaceKind,
    tree::{AgentSpaces, OwnAgents},
    watches::{Declared, Interest, Route},
};

use crate::daemon::Manager;

impl Summaries for Manager {
    fn summary_interests(&self) -> Vec<Interest> {
        vec![
            Interest::declared::<Summarized>(),
            Interest::all::<RepositoryChanges>(),
        ]
    }

    fn tracked_spaces(&self) -> BoxFuture<'_, BTreeSet<SpaceId>> {
        Box::pin(async move {
            let mut tracked: BTreeSet<SpaceId> = (self.agents.running_agent_workspaces().await)
                .into_iter()
                .collect();
            tracked.extend(self.agents.agent_queue().waiting_command_spaces());
            // A build's space whose build cannot be read now keeps its last
            // summary until its records change.
            let builds = self.agents.running_builds(self).await.unwrap_or_default();
            tracked.extend(builds.into_iter().map(|build| build.space_id));
            tracked
        })
    }

    fn space_facts<'a>(
        &'a self,
        among: Option<&'a BTreeSet<SpaceId>>,
    ) -> BoxFuture<'a, Result<Vec<SpaceFacts>>> {
        Box::pin(async move {
            let agents = self.spaces.tracked_agents(self).await;
            let around = Around {
                stops: self.agents.stop_candidates(QueuedLaunches::Cancel)?,
                own: self.agents.own_agents().await?,
                working: self.agents.working_agent_spaces().await?,
                running: running_agents(self.agents.running_agents().await?),
                queue: self.coordination.visible_queue(self).await?,
                builds: self.agents.running_builds(self).await?,
            };
            let (reader, among) = (self.spaces.reader(), among.cloned());
            (self.store)
                .read(move |read| {
                    let spaces = match among {
                        Some(ids) => (ids.iter())
                            .filter_map(|id| {
                                reader.listed(read, id, &around.own, &agents).transpose()
                            })
                            .collect::<Result<Vec<_>>>()?,
                        None => reader.every_listed(read, &around.own, &agents)?,
                    };
                    let with_agents = agents.with_reporting(read.state());
                    (spaces.into_iter())
                        .filter_map(|space| around.facts(read, &with_agents, space).transpose())
                        .collect()
                })
                .await
        })
    }
}

/// What the facts of every space read alike, outside a space's records.
struct Around {
    stops: StopCandidates,
    own: OwnAgents,
    working: HashSet<SpaceId>,
    running: HashMap<SpaceId, Agent>,
    queue: Vec<QueueEntry>,
    builds: Vec<RunningBuild>,
}

impl Around {
    /// The facts of `space`, none while it has no parent link, as when a
    /// removal took it after it was listed.
    fn facts(
        &self,
        read: &Read<'_>,
        with_agents: &AgentSpaces,
        space: Space,
    ) -> Result<Option<SpaceFacts>> {
        let state = read.state();
        let id = space.id.clone();
        let Some(parent) = shoal_store::parent_records::link(state, &id) else {
            return Ok(None);
        };
        let unfinished = (space.to_workspace().as_ref()).and_then(|workspace| {
            shoal_spaces::workspace::unfinished::unfinished_branch(state, workspace)
        });
        Ok(Some(SpaceFacts {
            parent: parent.parent_id.clone(),
            saved: shoal_agents::stopped_work::saves_work(state, &id),
            threads: shoal_coordination::threads::open_numbered_by(read, &id)?,
            approvals: shoal_coordination::approvals::row::pending::made_by(read, &id)?,
            running: self.running.get(&id).cloned(),
            stoppable: self.stops.stops(state, &space),
            works: self.working.contains(&id),
            awaits_activity: shoal_links::wait::followed::awaits_activity(state, &id)?,
            watches: shoal_watches::turns::woken(state, &id),
            own_agent: self.own.has(&id),
            agent: with_agents.has(read, &id)?,
            queued: (self.queue.iter())
                .filter(|entry| entry.space() == Some(&id))
                .cloned()
                .collect(),
            builds: (self.builds.iter())
                .filter(|build| build.space_id == id)
                .cloned()
                .collect(),
            unfinished,
            priority: shoal_spaces::spaces::priority::set_on(state, &id),
            space,
        }))
    }
}

/// The agent of each running execution whose agent's name is known, but
/// those Shoal stopped.
fn running_agents(agents: Vec<RunningAgent>) -> HashMap<SpaceId, Agent> {
    (agents.into_iter())
        .filter(|running| running.stopped.is_none())
        .filter_map(|running| Some((running.space_id, running.agent?)))
        .collect()
}

/// Routes each change to the spaces whose facts read the subjects its kind
/// declares: the space itself, the spaces of a worktree, the parties of a
/// thread and the space that made an approval request. Repositories take
/// [`RepositoryChanges`].
enum Summarized {}

impl Declared for Summarized {
    type Target = SpaceKind;

    fn follows(kind: &str) -> bool {
        kind != RepositoryKind::NAME
    }

    fn affected(before: &State, after: &State, affected: Vec<Affected>) -> Vec<Key> {
        let mut spaces = BTreeSet::new();
        for affected in affected {
            for state in [before, after] {
                spaces.extend(summarized(state, &affected));
            }
        }
        (spaces.into_iter())
            .map(|id| Key::new(id.as_str()))
            .collect()
    }
}

fn summarized(state: &State, affected: &Affected) -> Vec<SpaceId> {
    match affected {
        Affected::Space(id) | Affected::Members(id) => vec![id.clone()],
        Affected::Worktree(worktree) => worktree_spaces(state, worktree),
        Affected::Thread(thread) => shoal_coordination::threads::shown_parties(state, *thread),
        Affected::Approval(key) => (shoal_coordination::approvals::row::space_of(state, key))
            .into_iter()
            .collect(),
        Affected::Repository(_) | Affected::Alert(_) | Affected::File(_) => Vec::new(),
    }
}

/// Routes a repository's change to its spaces, unless it only records the
/// repository's use, which no summary reads but each new workspace writes.
enum RepositoryChanges {}

impl Route for RepositoryChanges {
    type Source = RepositoryKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let (was, is) = (
            before.get::<RepositoryKind>(key),
            after.get::<RepositoryKind>(key),
        );
        if let (Some(was), Some(is)) = (was, is)
            && was.same_but_use(is)
        {
            return Vec::new();
        }
        let mut spaces = BTreeSet::new();
        for state in [before, after] {
            let found = state.find::<SpaceKind>(&shoal_store::space_records::BY_REPOSITORY, key);
            spaces.extend(found.map(|space| Key::new(space.id.as_str())));
        }
        spaces.into_iter().collect()
    }
}

/// The workspace whose worktree `worktree` is, and each space with access
/// to it.
fn worktree_spaces(state: &State, worktree: &WorktreeId) -> Vec<SpaceId> {
    let accessors = shoal_spaces::accesses::records::accessors(state, worktree);
    let owner = shoal_store::spaces::worktree_row(state, worktree)
        .and_then(|row| shoal_store::spaces::worker(state, row))
        .map(|space| space.id.clone());
    (accessors.into_iter())
        .map(|access| access.space)
        .chain(owner)
        .collect()
}

#[cfg(test)]
mod tests;
