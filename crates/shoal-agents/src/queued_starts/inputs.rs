//! What a dispatcher pass reads in the store. Admission weighs every waiting
//! entry against the machine's shared limits, so a change to any record it
//! weighs reruns the whole policy. A waiting preparation reads its own
//! launch's blockers, so each change reaches only the preparations that
//! depend on it.
use shoal_ids::space_ids::SpaceId;
use shoal_store::agent_queue::AgentQueueKind;
use shoal_store::repositories::RepositoryKind;
use shoal_store::space_records::SpaceKind;
use shoal_store::watches::{Interest, SpaceDependents, Watch};
use shoal_store::workspace_records::WorkspaceKind;
use shoal_store::{Key, RecordedExecutionKind, State};

use crate::Agents;
use crate::agent_operations::AgentOperations;
use crate::cache_claims::ClaimedKind;
use crate::control::stops::StopKind;
use crate::daemon::Preparations;
use crate::executions::registrations::RegistrationKind;
use crate::idle_wakes::sleep::SleepKind;
use crate::oom_kills::KillKind;
use crate::pause::PauseKind;
use crate::queue::blockers::{dependents, records::BlockerRecordKind};
use crate::queue::store::record::QueuedEntryKind;
use crate::saved_agents::rows::SavedWorkKind;
use crate::turn_retry::store::RetryKind;
use crate::wake_timers::TimerKind;

/// The watches of admission's inputs and of the waiting preparations'
/// inputs, registered before the first pass reads either.
pub fn watch(agents: &Agents, preparations: &dyn Preparations) -> (Watch, Watch) {
    let prepared = prepared(preparations);
    (admission(agents), agents.store.watch_records(prepared))
}

/// The watch of what the queue's listing reads to say why each entry
/// waits: admission's inputs and what the launches wait for.
pub fn watch_listing(agents: &Agents, preparations: &dyn Preparations) -> Watch {
    let mut interests = admission_interests(agents);
    interests.extend(prepared(preparations));
    agents.store.watch_records(interests)
}

fn prepared(preparations: &dyn Preparations) -> Vec<Interest> {
    let mut prepared = Vec::from(dependents::interests());
    prepared.extend(preparations.interests());
    prepared
}

pub(crate) fn admission(agents: &Agents) -> Watch {
    agents.store.watch_records(admission_interests(agents))
}

fn admission_interests(agents: &Agents) -> Vec<Interest> {
    let mut interests = vec![
        // The entries, with what blocks them.
        Interest::all::<AgentQueueKind>(),
        Interest::all::<QueuedEntryKind>(),
        Interest::all::<BlockerRecordKind>(),
        // What holds a slot: executions, those that await reattachment and
        // the stopped agents' records.
        Interest::all::<RecordedExecutionKind>(),
        Interest::all::<RegistrationKind>(),
        Interest::all::<SavedWorkKind>(),
        // What holds the exclusive caches.
        Interest::all::<ClaimedKind>(),
        // What holds a restore back or lets it go.
        Interest::all::<StopKind>(),
        Interest::all::<KillKind>(),
        Interest::all::<SleepKind>(),
        Interest::all::<PauseKind>(),
        // Restarts that start from the queue.
        Interest::all::<AgentOperations>(),
        // The spaces, worktrees and repositories entries start in.
        Interest::all::<SpaceKind>(),
        Interest::all::<WorkspaceKind>(),
        Interest::all::<RepositoryKind>(),
        // What wakes an asleep agent, only where a restore waits for it.
        Interest::space_dependents::<TimerKind, AwaitingRestores>(),
        Interest::space_dependents::<RetryKind, AwaitingRestores>(),
        shoal_daemon_base::alerts::space_dependents::<AwaitingRestores>(),
    ];
    let records = &agents.records;
    interests.extend(records.spaces().admission_interests());
    interests.extend(records.links().admission_interests());
    interests.extend(records.jobs().admission_interests());
    interests.extend(records.pool().admission_interests());
    interests
}

/// The restores queued in a space or in a space above it, whose agent
/// receives its activity, which what wakes an asleep agent may let go.
pub struct AwaitingRestores;

impl SpaceDependents for AwaitingRestores {
    type Target = AgentQueueKind;

    fn dependents(state: &State, space: &SpaceId) -> Vec<Key> {
        let spaces = std::iter::once(space.clone()).chain(shoal_store::tree::above(state, space));
        let restores = spaces
            .flat_map(|space| crate::queue::store::restores_in(state, &space).collect::<Vec<_>>());
        restores
            .map(|restore| Key::new(restore.id.as_str()))
            .collect()
    }
}

#[cfg(test)]
mod tests;
