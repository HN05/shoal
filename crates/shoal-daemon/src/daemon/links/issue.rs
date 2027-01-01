#[cfg(test)]
pub(crate) use crate::model::Actor;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{State, Write};

use anyhow::Result;

mod agents;
mod assignees;
mod claims;

use crate::forge::items::reference::ItemRef;
use shoal_links::issue::{
    agents::{self as agent_records},
    assignees::{self as assignee_records, Dropped},
};

pub(crate) fn removed_assignees(state: &State, id: &SpaceId) -> Result<Vec<Dropped>> {
    let issues = shoal_links::linked::assigned_urls(state, id)?;
    Ok(assignee_records::dropped(state, id, &issues))
}

pub(crate) fn removed_issues(state: &State, id: &SpaceId) -> Result<Vec<ItemRef>> {
    agent_records::settled_here(state, id)
}

pub(crate) fn agent_ended(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    agent_records::agent_ended(db, id)
}

#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;
