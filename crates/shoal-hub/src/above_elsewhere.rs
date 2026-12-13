use std::{collections::HashSet, sync::Mutex, time::Duration};

use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::directory::Directory;
use tokio::time::Instant;

use crate::{Hub, daemon::Daemon, tree::chain_from};

/// A cleanup pass asks for every space, and so reads the hub's directory once. The reports the directory lists lag
/// behind their machines about as long.
const FRESH: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct AboveElsewhere(Mutex<Option<(Instant, HashSet<SpaceId>)>>);

impl AboveElsewhere {
    fn of(&self, id: &SpaceId) -> Option<bool> {
        let last = self.0.lock().unwrap();
        let (_, above) = last.as_ref().filter(|(read, _)| read.elapsed() < FRESH)?;
        Some(above.contains(id))
    }
}

impl Hub {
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
