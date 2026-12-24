//! The writes that route, decide and withdraw a request, with the follow-ups
//! they leave, for tests of a daemon that crashes before it runs them.
use anyhow::{Context, Result};
use shoal_ids::space_ids::SpaceId;

use super::{by_key, routing, store};
use crate::{Coordination, follow_ups::FollowUps};

impl Coordination {
    /// Route the request `key` to `decider` as passing it on does.
    pub async fn commit_route_for_test(&self, key: &str, decider: &SpaceId) -> Result<FollowUps> {
        let (key, decider, records) = (key.to_owned(), decider.clone(), self.records.clone());
        let (_, follow_ups) = (self.store)
            .write(move |tx| routing::route(tx, &*records, &key, &decider, None, None))
            .await?;
        Ok(follow_ups)
    }

    /// Decide the request `key` as the user's decision does.
    pub async fn commit_decision_for_test(&self, key: &str, approve: bool) -> Result<FollowUps> {
        let (key, records) = (key.to_owned(), self.records.clone());
        let (_, follow_ups) = (self.store)
            .write(move |tx| routing::decide_and_place(tx, &key, approve, &*records))
            .await?;
        Ok(follow_ups)
    }

    /// Withdraw the request `key` as its requester's withdrawal does.
    pub async fn commit_withdrawal_for_test(&self, key: &str) -> Result<FollowUps> {
        let (key, records) = (key.to_owned(), self.records.clone());
        let (_, follow_ups) = (self.store)
            .write(move |tx| {
                let selected = by_key(&tx.read(), &key)?.context("no such request")?;
                store::record_withdrawal(tx, &*records, &selected)
            })
            .await?;
        Ok(follow_ups)
    }
}
