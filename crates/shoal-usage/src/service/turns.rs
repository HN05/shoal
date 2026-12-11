use std::collections::{HashMap, HashSet};

use anyhow::Result;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::{change_log::Sequence, usage::Turn};

use super::Meter;
use crate::{
    history,
    turns::{self, FirstTurn},
};

impl Meter {
    /// The latest turn of an agent of the space `space` whose usage is
    /// recorded.
    pub async fn latest_turn(&self, space: &SpaceId) -> Result<Option<Turn>> {
        let space = space.clone();
        (self.store)
            .read_log(move |db| Ok(turns::latest(&history::newest(db, &space)?)))
            .await
    }

    /// The first turn of each agent of the space `space` that `started`
    /// names by its execution, with the log entry that recorded its start.
    pub async fn first_turns(
        &self,
        space: &SpaceId,
        started: Vec<(ExecutionId, Sequence)>,
    ) -> Result<HashMap<ExecutionId, FirstTurn>> {
        let Some(after) = started.iter().map(|(_, sequence)| *sequence).min() else {
            return Ok(HashMap::new());
        };
        let executions: HashSet<ExecutionId> = started
            .into_iter()
            .map(|(execution, _)| execution)
            .collect();
        let space = space.clone();
        (self.store)
            .read_log(move |db| {
                let enough = |records: &[_]| turns::hold_first_turns(records, &executions);
                let records = history::after(db, &space, after, enough)?;
                Ok(turns::first_turns(&records, &executions))
            })
            .await
    }
}
