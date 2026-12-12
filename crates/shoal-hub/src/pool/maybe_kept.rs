use std::collections::HashSet;

use shoal_ids::space_ids::SpaceId;
use tokio::sync::Mutex;

/// The claims of this machine whose bid the hub may keep in a bid window:
/// one it answered pending, or whose answer never came. This run knows
/// nothing of the bids a claim made before it, so each claim it finds as
/// it first bids counts as one.
#[derive(Default)]
pub(crate) struct MaybeKept(Mutex<Known>);

#[derive(Default)]
struct Known {
    /// Whether this run bid before, so it found the claims made before it.
    found: bool,
    spaces: HashSet<SpaceId>,
}

impl MaybeKept {
    /// Count each of the bidding claims of `spaces` as one whose bid the
    /// hub may keep, on this run's first bids.
    pub(super) async fn find(&self, spaces: impl Iterator<Item = SpaceId>) {
        let mut known = self.0.lock().await;
        if !known.found {
            known.found = true;
            known.spaces.extend(spaces);
        }
    }

    /// Note whether the hub may keep the bid of the claim of `space`,
    /// returning whether it may keep any bid of the claim.
    pub(super) async fn note(&self, space: &SpaceId, kept: Option<bool>) -> bool {
        let mut known = self.0.lock().await;
        match kept {
            Some(true) => {
                known.spaces.insert(space.clone());
            }
            Some(false) => {
                known.spaces.remove(space);
            }
            None => {}
        }
        known.spaces.contains(space)
    }
}

#[cfg(test)]
mod tests;
