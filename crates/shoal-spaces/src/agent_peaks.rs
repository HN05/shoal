use std::{collections::HashMap, time::Duration};

use shoal_ids::space_ids::SpaceId;
use tokio::time::Instant;

pub const NUDGE_ABOVE_BYTES: u64 = 2 << 30;

pub const NUDGE_INTERVAL: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Default)]
pub struct AgentPeaks {
    spaces: HashMap<SpaceId, Held>,
}

#[derive(Debug, Default)]
struct Held {
    base: Option<u64>,
    latest: u64,
    peak: u64,
    told: Option<Instant>,
}

impl AgentPeaks {
    pub fn observe(&mut self, held: impl IntoIterator<Item = (SpaceId, u64)>) {
        let held: HashMap<SpaceId, u64> = held.into_iter().collect();
        self.spaces.retain(|space, _| held.contains_key(space));
        for (space, memory) in held {
            let entry = self.spaces.entry(space).or_default();
            entry.latest = memory;
            entry.peak = entry.peak.max(memory);
        }
    }

    pub fn rise_after_call(&mut self, space: &SpaceId, now: Instant) -> Option<u64> {
        let held = self.spaces.get_mut(space)?;
        let rise = (held.base).map(|base| held.peak.saturating_sub(base));
        held.base = Some(held.latest);
        held.peak = held.latest;
        let told_lately = (held.told).is_some_and(|told| now.duration_since(told) < NUDGE_INTERVAL);
        let rise = rise.filter(|rise| *rise > NUDGE_ABOVE_BYTES && !told_lately)?;
        held.told = Some(now);
        Some(rise)
    }
}

#[cfg(test)]
mod tests;
