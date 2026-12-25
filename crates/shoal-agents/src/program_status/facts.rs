use anyhow::Result;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_store::Read;

use crate::{
    daemon::{Done, Ready, Records, SpaceStatus, Steps, Waiting},
    queue,
    state::{AgentState, TurnFailure},
    turn_retry, turn_state,
};

pub struct Facts {
    pub name: String,
    pub thread: Option<Waiting>,
    pub approval: Option<Waiting>,
    pub turn_failure: Option<TurnFailure>,
    pub done: Option<Done>,
    pub ready: Option<Ready>,
    pub asleep: Option<String>,
    pub turn: Option<AgentState>,
    pub progress: Steps,
}

pub fn read(
    db: &Read<'_>,
    records: &dyn Records,
    id: &SpaceId,
    execution: &ExecutionId,
    pushing: &dyn Fn(&str) -> bool,
) -> Result<Option<Facts>> {
    let Some(space) = records.spaces().space_status(db, id, pushing)? else {
        return Ok(None);
    };
    let SpaceStatus {
        name,
        thread,
        approval,
        done,
        ready,
        progress,
    } = space;
    Ok(Some(Facts {
        name,
        thread,
        approval,
        turn_failure: turn_retry::unretried::failure(db.state(), execution),
        done,
        ready,
        asleep: queue::asleep::current(db.state(), id, true, crate::time::UnixTime::now())
            .map(|asleep| asleep.reason()),
        turn: turn_state::current(db.state(), id).map(|status| status.state),
        progress,
    }))
}
