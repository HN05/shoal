//! Whether a reparent goes ahead, from what its transaction read of the
//! tree.
use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;

/// What holds a space a reparent involves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// A removal reserved it, its own or that of a space above.
    Removal,
    /// A recorded move takes it, as the moved space or one it carries.
    Move,
}

/// What a reparent read inside its transaction: the parent the space has,
/// the one asked for, none for the top level, whether that one still
/// exists here or as the hub listed it elsewhere, whether the space is the
/// machine's own work below the system space, and what holds the space or
/// either parent.
#[derive(Debug, Clone)]
pub struct Placement {
    pub machine_work: bool,
    pub current: Option<SpaceId>,
    pub wanted: Option<SpaceId>,
    pub wanted_exists: bool,
    pub holds: Vec<Hold>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The space is below the parent asked for already.
    Unchanged,
    Reparent,
}

/// A removal or move that holds the space or either parent refuses the
/// change: a removal that listed the spaces below one of them would miss
/// the space or take it, and a move would carry the tree as it was.
pub fn decide(placement: &Placement) -> Result<Change> {
    // The machine's own work stays below the system space, so none of it
    // escapes its restrictions.
    if placement.machine_work {
        bail!("the space is the machine's own work, which stays below the system space");
    }
    if placement.current == placement.wanted {
        return Ok(Change::Unchanged);
    }
    // A parent here whose removal ended since the request found it.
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
