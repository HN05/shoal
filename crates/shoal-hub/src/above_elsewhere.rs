//! The spaces with a space below them on another machine, which keeps them
//! from idle and merged cleanup, read from the hub's directory at most once
//! every [`FRESH`].
use std::{collections::HashSet, sync::Mutex, time::Duration};

use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::directory::Directory;
use tokio::time::Instant;

use crate::{Hub, daemon::Daemon, tree::chain_from};

/// How long a reading stands. A cleanup pass asks for every space, and so
/// reads the hub's directory once. The reports the directory lists lag
/// behind their machines about as long.
const FRESH: Duration = Duration::from_secs(5);

/// The spaces with a space below them elsewhere, as last read, and when.
#[derive(Default)]
pub(super) struct AboveElsewhere(Mutex<Option<(Instant, HashSet<SpaceId>)>>);

impl AboveElsewhere {
    /// Whether the space `id` has a space below it elsewhere, while the
    /// last reading is fresh.
    fn of(&self, id: &SpaceId) -> Option<bool> {
        let last = self.0.lock().unwrap();
        let (_, above) = last.as_ref().filter(|(read, _)| read.elapsed() < FRESH)?;
        Some(above.contains(id))
    }
}

impl Hub {
    /// Whether a space below the space `id`, at any depth, runs on another
    /// machine or waits in the hub's pool, as the hub lists the tree, or as
    /// it last did while it cannot be asked. Reads at most once every
    /// [`FRESH`].
    pub async fn below_elsewhere(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        if let Some(below) = self.above_elsewhere.of(id) {
            return Ok(below);
        }
        let above = match self.directory_or_known(daemon).await? {
            Some((machine, directory)) => above_elsewhere(&directory, &machine),
            None => HashSet::new(),
        };
        let below = above.contains(id);
        *self.above_elsewhere.0.lock().unwrap() = Some((Instant::now(), above));
        Ok(below)
    }
}

/// The spaces `directory` lists above a space on a machine other than
/// `here` or in the hub's pool.
fn above_elsewhere(directory: &Directory, here: &MemberId) -> HashSet<SpaceId> {
    let away = (directory.tree_spaces()).filter(|listed| listed.away_from(here));
    away.flat_map(|listed| {
        chain_from(directory, listed.space.id.clone())
            .into_iter()
            .skip(1)
    })
    .collect()
}

#[cfg(test)]
mod tests;
