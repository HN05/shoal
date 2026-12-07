//! The hub's pool as a test has it offer this machine its starts, and the
//! claims this machine's admission holds for those it bids for.
use anyhow::Result;
use futures_util::future::BoxFuture;
use rusqlite::Connection;

use super::Recorded;
use crate::{
    daemon::{Pool, PoolRecords},
    queue::pooled::{PoolClaim, PooledOffer},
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

    /// Records the bid's claim, which a test settles itself.
    fn hold_pooled<'a>(&'a self, offer: &'a PooledOffer) -> BoxFuture<'a, Result<()>> {
        self.pool_claims.lock().unwrap().push(PoolClaim {
            space: offer.space.clone(),
            repository: offer.repository.clone(),
            recorded: false,
        });
        Box::pin(async { Ok(()) })
    }
}

impl PoolRecords for Recorded {
    fn pool_claims(&self, _: &Connection) -> Result<Vec<PoolClaim>> {
        Ok(self.pool_claims.lock().unwrap().clone())
    }
}
