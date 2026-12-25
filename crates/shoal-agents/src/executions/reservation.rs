use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::State;
use shoal_store::lifecycle::{Lifecycle, lifecycle};

use crate::state::WorkspaceState;

#[derive(Debug)]
pub struct Reserved(pub WorkspaceState);

impl std::fmt::Display for Reserved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "workspace is {}", self.0)
    }
}

impl std::error::Error for Reserved {}

pub fn ensure_unreserved(state: &State, id: &SpaceId) -> Result<()> {
    match lifecycle(state, id) {
        Some(Lifecycle { state, .. }) if state.passes() => Err(Reserved(state).into()),
        _ => Ok(()),
    }
}
