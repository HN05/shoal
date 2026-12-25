//! The hub's pool as a test has it offer this machine its starts, and the
//! claims this machine's admission holds for those it bids for.
use anyhow::Result;
use futures_util::future::BoxFuture;

use super::Recorded;
use crate::{
    daemon::{Pool, PoolRecords},
    queue::pooled::{ClaimStep, ClaimedWork, PoolClaim, PooledOffer},
};

impl Pool for Recorded {
    fn pooled_offers(&self) -> BoxFuture<'_, Result<Vec<PooledOffer>>> {
        let claims = self.pool_claims.lock().unwrap().clone();
        let offers = self.pool_offers.lock().unwrap().clone();
        let unclaimed = (offers.into_iter())
            .filter(|offer| !claims.iter().any(|claim| claim.space == offer.space))
            .collect();
        Box::pin(async move { Ok(unclaimed) })
    }

    /// Records the bid's claim, which a test settles itself, and whether
    /// it displaces.
    fn hold_pooled<'a>(
        &'a self,
        offer: &'a PooledOffer,
        claimed: ClaimedWork,
        displaces: bool,
    ) -> BoxFuture<'a, Result<()>> {
        self.pool_claims.lock().unwrap().push(PoolClaim {
            space: offer.space.clone(),
            repository: offer.repository.clone(),
            step: ClaimStep::Bidding,
            work: claimed,
            asked_at_once: false,
        });
        (self.pool_bids.lock().unwrap()).insert(offer.space.clone(), displaces);
        Box::pin(async { Ok(()) })
    }
}

impl PoolRecords for Recorded {
    /// A test's claims change in memory.
    fn admission_interests(&self) -> Vec<shoal_store::watches::Interest> {
        Vec::new()
    }

    fn pool_claims(&self, _: &shoal_store::State) -> Vec<PoolClaim> {
        self.pool_claims.lock().unwrap().clone()
    }
}
