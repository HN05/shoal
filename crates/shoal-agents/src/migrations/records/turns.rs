//! The move into records of what the agents schema keeps of each space's
//! turns: the rest of its reported state, its turn retry and its turn
//! count.
use anyhow::Result;
use rusqlite::Connection;

use super::{Moved, by_space};

const MOVED: &[Moved] = &[
    Moved {
        kind: "agent_states",
        rows: "SELECT space_id,record FROM agent_states",
        key: by_space,
        space: Some("space_id"),
    },
    Moved {
        kind: "turn_retries",
        rows: "SELECT space_id,record FROM turn_retries",
        key: by_space,
        space: Some("space_id"),
    },
    Moved {
        kind: "space_turns",
        rows: "SELECT space_id,record FROM space_turns",
        key: by_space,
        space: Some("space_id"),
    },
];

/// Append their records, before their tables go.
pub(crate) fn move_into_records(db: &Connection) -> Result<()> {
    MOVED.iter().try_for_each(|moved| moved.run(db))
}
