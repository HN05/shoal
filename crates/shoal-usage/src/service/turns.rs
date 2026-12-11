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
    pub async fn latest_turn(&self, space: &SpaceId) -> Result<Option<Turn>> {
        let space = space.clone();
        (self.store)
            .read_log(move |db| Ok(turns::latest(&history::newest(db, &space)?)))
            .await
    }

    pub async fn first_turns(
        &self,
        space: &SpaceId,
        started: Vec<(ExecutionId, Sequence)>,
        through: Sequence,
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
                let records = history::between(db, &space, after, through)?;
                Ok(turns::first_turns(&records, &executions))
            })
            .await
    }
}
