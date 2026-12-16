use std::marker::PhantomData;

use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_store::agent_queue::{self, AgentQueueKind, StoredQueueEntry};
use shoal_store::agent_states::{self, AgentStateKind};
use shoal_store::kinds::Kind;
use shoal_store::space_records::SpaceKind;
use shoal_store::watches::{Interest, Route, Watch};
use shoal_store::{Key, State};

use crate::Agents;
use crate::control::stops::StopKind;
use crate::oom_kills::KillKind;
use crate::queue::store::record::{self, QueuedEntryKind, StoredQueued};
use crate::turn_retry::unretried::UnretriedKind;
use crate::turn_state::store::StateKind;

pub(super) fn watch(agents: &Agents, id: &SpaceId, execution: &ExecutionId) -> Watch {
    let space = Key::new(id.as_str());
    let mut interests = agents.records.spaces().status_interests(id);
    interests.extend([
        Interest::one::<UnretriedKind>(Key::new(execution.as_str())),
        Interest::one::<AgentStateKind>(space.clone()),
        Interest::one::<StateKind>(space.clone()),
        agent_states::reporting_execution(id),
        Interest::one::<KillKind>(space.clone()),
        Interest::one::<Restore<AgentQueueKind>>(space.clone()),
        Interest::one::<Restore<QueuedEntryKind>>(space.clone()),
        Interest::one::<Stop>(space),
    ]);
    agents.store.watch_records(interests)
}

fn automatic_restore(state: &State, entry: &StoredQueueEntry) -> Option<Key> {
    entry.execution()?;
    let StoredQueued::Restore(restore) = record::get(state, &entry.id)? else {
        return None;
    };
    let space = entry.space_id.as_ref()?;
    restore.automatic.then(|| Key::new(space.as_str()))
}

struct Restore<K>(PhantomData<K>);

impl<K: Kind> Route for Restore<K> {
    type Source = K;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        [before, after]
            .into_iter()
            .filter_map(|state| automatic_restore(state, state.get::<AgentQueueKind>(key)?))
            .collect()
    }
}

struct Stop;

impl Route for Stop {
    type Source = StopKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let execution = ExecutionId::from(key.as_str().to_owned());
        [before, after]
            .into_iter()
            .filter_map(|state| {
                automatic_restore(state, agent_queue::of_execution(state, &execution)?)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
