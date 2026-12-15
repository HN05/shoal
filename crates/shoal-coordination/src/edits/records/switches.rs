//! Which thread each space's agent works for, which its next edits are
//! for.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::edits::destination::EditThread;
use crate::ids;
use crate::threads::ThreadStateKind;
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    /// The thread a space's agent works for, which goes with the space and
    /// the thread.
    pub(crate) SwitchKind(StoredSwitch) kind space_current_thread {
        const REFERENCES: &'static [Reference<StoredSwitch>] = &[
            Reference::kind::<shoal_store::space_records::SpaceKind>("space",
                |switch| Some(Key::new(switch.space_id.as_str())),
                OnRemove::Cascade,
            ),
            Reference::kind::<ThreadStateKind>(
                "thread",
                |switch| switch.thread_id.local().map(ids::key),
                OnRemove::Cascade,
            ),
        ];
        const INDEXES: &'static [Index<StoredSwitch>] = &[BY_THREAD];

        fn key(switch: &StoredSwitch) -> Key {
            Key::new(switch.space_id.as_str())
        }

        fn space(switch: &StoredSwitch) -> Option<SpaceId> {
            Some(switch.space_id.clone())
        }

        fn affects(_state: &State, switch: &StoredSwitch) -> Vec<Affected> {
            let mut affected = vec![Affected::Space(switch.space_id.clone())];
            affected.extend(switch.thread_id.local().map(Affected::Thread));
            affected
        }
    }
    schema = crate::SCHEMA;
    writer = SwitchWriter;
    samples = vec![
        StoredSwitch { space_id: "work".into(), thread_id: EditThread::Local(1) },
        StoredSwitch {
            space_id: "other".into(),
            thread_id: EditThread::Remote(crate::edits::destination::RemoteThread::sample()),
        },
    ];
}

/// The spaces whose agents work for each thread.
const BY_THREAD: Index<StoredSwitch> = Index {
    name: "by_thread",
    key: |switch| switch.thread_id.local().map(ids::key),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSwitch {
    space_id: SpaceId,
    thread_id: EditThread,
}

/// The thread the space `space`'s agent works for now.
pub(in crate::edits) fn current_thread(state: &State, space: &SpaceId) -> Option<EditThread> {
    let switch = state.get::<SwitchKind>(&Key::new(space.as_str()))?;
    Some(switch.thread_id.clone())
}

/// Whether the agent of the space `space` works for the thread `thread`.
pub(crate) fn works_for(state: &State, space: &SpaceId, thread: i64) -> bool {
    current_thread(state, space) == Some(EditThread::Local(thread))
}

/// Record that the space `space`'s agent works for the thread `thread`,
/// or none.
pub(in crate::edits) fn switch(
    tx: &Write<'_>,
    space: &SpaceId,
    thread: Option<EditThread>,
) -> Result<()> {
    match thread {
        Some(thread) => {
            let switch = StoredSwitch {
                space_id: space.clone(),
                thread_id: thread,
            };
            tx.put(&SwitchWriter::new(), switch);
        }
        None => {
            tx.remove(&SwitchWriter::new(), &Key::new(space.as_str()));
        }
    }
    Ok(())
}

/// Stop the spaces whose agents work for the thread `thread` doing so once
/// it is resolved, or once it is neither held nor opened by their space.
pub(crate) fn drop_stale_switches(tx: &Write<'_>, thread: i64) -> Result<()> {
    let state = tx.state();
    let Some(stored) = crate::threads::stored_thread(&state, thread) else {
        return Ok(());
    };
    for switch in state.find::<SwitchKind>(&BY_THREAD, &ids::key(thread)) {
        let party = switch.space_id == stored.holder_id || switch.space_id == stored.space_id;
        if !stored.is_open() || !party {
            tx.remove(&SwitchWriter::new(), &Key::new(switch.space_id.as_str()));
        }
    }
    Ok(())
}
