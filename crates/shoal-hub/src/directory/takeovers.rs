use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::State;

use super::records::holder;
use crate::time::UnixTime;

pub(crate) fn owners_package(state: &State, id: &SpaceId) -> Result<Option<(MemberId, UnixTime)>> {
    let Some(owner) = holder(state, id) else {
        return Ok(None);
    };
    let built_at = crate::packages::built_at_of(state, id, &owner)?;
    Ok(built_at.map(|built_at| (owner, built_at)))
}
