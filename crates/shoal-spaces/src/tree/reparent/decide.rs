use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Removal,
    Move,
}

#[derive(Debug, Clone)]
pub struct Placement {
    pub machine_work: bool,
    pub current: SpaceId,
    pub wanted: SpaceId,
    pub wanted_exists: bool,
    pub holds: Vec<Hold>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Unchanged,
    Reparent,
}

/// A removal that listed the spaces below one of them would miss the space or
/// take it, and a move would carry the tree as it was.
pub fn decide(placement: &Placement) -> Result<Change> {
    // The machine's own work stays below the system space, so none of it
    // escapes its restrictions.
    if placement.machine_work {
        bail!("the space is the machine's own work, which stays below the system space");
    }
    if placement.current == placement.wanted {
        return Ok(Change::Unchanged);
    }
    if !placement.wanted_exists {
        bail!("the parent no longer exists");
    }
    if placement.holds.contains(&Hold::Removal) {
        bail!("a removal holds the space or one of its parents; try again once it ends");
    }
    if placement.holds.contains(&Hold::Move) {
        bail!("a move holds the space or one of its parents; try again once it ends");
    }
    Ok(Change::Reparent)
}

#[cfg(test)]
mod tests;
