use std::collections::HashSet;

use shoal_ids::space_ids::SpaceId;
use tokio::sync::Mutex;

/// The claims of this machine whose bid the hub may keep in a bid window:
/// one it answered pending, or whose answer never came. This run knows
/// nothing of the bids a claim made before it, so each claim it found as
/// it started counts as one.
#[derive(Default)]
pub(crate) struct MaybeKept(Mutex<HashSet<SpaceId>>);

impl MaybeKept {
    /// Count each bidding claim of `spaces`, which this run found as it
    /// started, as one whose bid the hub may keep.
    pub(super) async fn found(&self, spaces: impl Iterator<Item = SpaceId>) {
        self.0.lock().await.extend(spaces);
    }

    /// Forget the claim of `space`, which ended, so a later claim of the
    /// space starts with none of its bids kept.
    pub(super) async fn forget(&self, space: &SpaceId) {
        self.0.lock().await.remove(space);
    }

    /// Forget every claim, as this machine drops them all.
    pub(super) async fn forget_all(&self) {
        self.0.lock().await.clear();
    }

    /// Forget each claim but the bidding ones of `bidding`, as one ended
    /// some other way, such as with its repository.
    pub(super) async fn keep_only(&self, bidding: &HashSet<SpaceId>) {
        self.0.lock().await.retain(|space| bidding.contains(space));
    }

    /// Note whether the hub may keep the bid of the claim of `space`,
    /// returning whether it may keep any bid of the claim.
    pub(super) async fn note(&self, space: &SpaceId, kept: Option<bool>) -> bool {
        let mut known = self.0.lock().await;
        match kept {
            Some(true) => {
                known.insert(space.clone());
            }
            Some(false) => {
                known.remove(space);
            }
            None => {}
        }
        known.contains(space)
    }
}

#[cfg(test)]
mod tests;
