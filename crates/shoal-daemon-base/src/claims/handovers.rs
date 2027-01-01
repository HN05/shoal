use anyhow::{Context as _, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_store::State;

use super::{Claim, ClaimId, ClaimKind, Claims, Wanted, records};

#[must_use = "hand-overs are released when they drop"]
#[derive(Debug)]
pub struct Handovers(Claim);

impl Handovers {
    pub fn authority(&self) -> HandoverAuthority {
        HandoverAuthority(self.0.id())
    }

    pub async fn release(self) -> Result<()> {
        self.0.release().await
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandoverAuthority(ClaimId);

impl HandoverAuthority {
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(id: i64) -> Self {
        Self(ClaimId::for_test(id))
    }

    pub fn covers(self, state: &State, id: &SpaceId) -> bool {
        records::covers(state, self.0, ClaimKind::AgentHandover, id.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandoverHold {
    Free,
    Within(HandoverAuthority),
}

impl Claims {
    /// Taken before a repository's registry claim or gates.
    pub async fn handovers(&self, ids: impl IntoIterator<Item = &SpaceId>) -> Result<Handovers> {
        self.take(wanted(ids)).await.map(Handovers)
    }

    pub async fn try_handovers(
        &self,
        ids: impl IntoIterator<Item = &SpaceId>,
    ) -> Result<Option<Handovers>> {
        Ok(self.try_take(wanted(ids)).await?.map(Handovers))
    }

    /// A stop within hand-overs that do not cover the space never waits for the
    /// space's own, since their holder may hold what that space's holder waits
    /// for.
    pub async fn handover_within(
        &self,
        id: &SpaceId,
        hold: HandoverHold,
    ) -> Result<Option<Handovers>> {
        match hold {
            HandoverHold::Free => self.handovers([id]).await.map(Some),
            HandoverHold::Within(authority) if authority.covers(&self.store.state(), id) => {
                Ok(None)
            }
            HandoverHold::Within(_) => (self.try_handovers([id]).await?)
                .with_context(|| format!("space {id} hands its agent over; try again once it has"))
                .map(Some),
        }
    }
}

fn wanted<'a>(ids: impl IntoIterator<Item = &'a SpaceId>) -> Wanted {
    Wanted::exclusive(ClaimKind::AgentHandover, ids)
}

#[cfg(test)]
mod tests;
