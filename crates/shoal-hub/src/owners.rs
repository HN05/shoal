//! Which machine owns a space ID, as the hub's directory says, so the same
//! space never runs on two machines.
use anyhow::{Result, anyhow, bail};
use shoal_ids::{
    member_ids::MemberId,
    move_tickets::MoveTicket,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::hub::{
    directory::SpaceOwner,
    link::{Call, Reply},
};

use super::{membership, session};
use crate::{Hub, daemon::Daemon, log, refusal::Reason};

/// Why the claim of a space that a move through the hub brings failed.
#[derive(Debug)]
pub enum ClaimFailure {
    /// The hub refused the claim.
    Refused(anyhow::Error),
    /// The call never reached the hub, which took no claim and decided
    /// nothing.
    Unreachable(anyhow::Error),
    /// The hub may have taken it, as when its answer never came.
    Unknown(anyhow::Error),
}

impl ClaimFailure {
    /// The failure a call to claim a space failed with `error` is.
    fn of(error: anyhow::Error) -> Self {
        let unreachable =
            error.is::<session::Unsent>() || Reason::of(&error) == Some(Reason::MachineUnreachable);
        match (error.is::<session::Unanswered>(), unreachable) {
            (true, _) => Self::Unknown(error),
            (false, true) => Self::Unreachable(error),
            (false, false) => Self::Refused(error),
        }
    }
}

impl Hub {
    /// Refuse to open the space `id` again while the hub lists it on
    /// another machine. A hub that cannot be asked lets it, and a space
    /// then on two machines shows as a conflict once both report it. A
    /// machine that last reported the space moved away runs it no longer,
    /// though the hub lists it there until that machine reports its end.
    /// This machine then [claims the space](Self::claim_restored), so its
    /// report takes the ID over as an import's does.
    pub async fn refuse_live_elsewhere(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        let owner = match self.owner_elsewhere(daemon, id).await {
            Ok(owner) => owner,
            Err(error) => {
                log!("hub: could not ask which machine has space {id}: {error:#}");
                None
            }
        };
        match owner {
            None => Ok(()),
            Some(SpaceOwner {
                moved_away: true, ..
            }) => self.claim_restored(daemon, id).await,
            Some(SpaceOwner {
                machine, number, ..
            }) => {
                let name = &machine.name;
                bail!(
                    "space {number} runs on machine {name}; to have it here, run shoal move {number} --machine with this machine's name, or keep it there and copy it as a new space with shoal start --copy {number}"
                )
            }
        }
    }

    /// Claim the space `id`, whose removal record this machine restores, at
    /// the hub, which grants the claim only while no other machine runs the
    /// space or claims it, and keep the number the hub keeps for it. A hub
    /// that cannot be asked takes no claim, and the restore goes on.
    async fn claim_restored(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        let claimed = match self.is_hub(daemon) {
            true => {
                let own = self.own_member().await?;
                self.record_restore_claim(&own, id).await
            }
            false => match self
                .through_hub(Call::ClaimRestored { space: id.clone() })
                .await
            {
                Ok(Reply::Claimed(number)) => Ok(number),
                Ok(reply) => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
                Err(error) => Err(error),
            },
        };
        match self.keep_claimed_number(id, claimed).await {
            Ok(()) => Ok(()),
            Err(ClaimFailure::Refused(error)) => Err(error.context("the hub took no claim of it")),
            Err(ClaimFailure::Unreachable(error) | ClaimFailure::Unknown(error)) => {
                log!("hub: could not claim space {id}, which this machine restores: {error:#}");
                Ok(())
            }
        }
    }

    /// Claim the space `id`, which this machine imports as another moves it
    /// here, at the hub. The claim lets this machine's report take the ID over
    /// without a conflict. Keeps the number the hub keeps for the space, for
    /// the import to record. A hub that cannot be asked takes no claim, and the
    /// space shows as a conflict until the other machine ends it.
    pub async fn claim_space(&self, daemon: &dyn Daemon, id: &SpaceId) {
        if let Err(error) = self.claim_if_joined(daemon, id).await {
            log!("hub: could not claim space {id}: {error:#}");
        }
    }

    /// Claim the space `id` at the hub as [`Self::claim_space`] does, on
    /// the hub or a machine that joined one, and keep the number the hub
    /// keeps for it, if any.
    async fn claim_if_joined(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        if !self.is_hub(daemon) && self.store.read(|db| membership::load(db)).await?.is_none() {
            return Ok(());
        }
        if let Some(number) = self.claim_at_hub(daemon, id, (None, false)).await? {
            self.keep_imported_number(id, number).await?;
        }
        Ok(())
    }

    /// Claim the space `id` at the hub for the move `ticket`, which this machine
    /// imports, and keep the number the hub keeps for it. The claim stands
    /// without the number too. The hub refuses it while it cannot be asked, or
    /// once the move's source settled the move without it; the import then
    /// records nothing. A claim whose answer never came may stand.
    pub async fn claim_moved(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        ticket: &MoveTicket,
    ) -> Result<(), ClaimFailure> {
        let claimed = self.claim_at_hub(daemon, id, (Some(ticket), false)).await;
        self.keep_claimed_number(id, claimed).await
    }

    /// Claim the space `id` at the hub for this machine's takeover of it from
    /// the hub's package, and keep the number the hub keeps for it. The claim
    /// stands without the number too. The hub refuses it while it cannot be
    /// asked, or once the space's machine is connected again; the import then
    /// records nothing. A claim whose answer never came may stand.
    pub async fn claim_taken_over(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<(), ClaimFailure> {
        let claimed = self.claim_at_hub(daemon, id, (None, true)).await;
        self.keep_claimed_number(id, claimed).await
    }

    /// Keep the number the hub keeps for the space `id` once `claimed`
    /// stood, failing as the claim did.
    async fn keep_claimed_number(
        &self,
        id: &SpaceId,
        claimed: Result<Option<SpaceNumber>>,
    ) -> Result<(), ClaimFailure> {
        if let Some(number) = claimed.map_err(ClaimFailure::of)?
            && let Err(error) = self.keep_imported_number(id, number).await
        {
            log!("hub: could not keep the number of space {id}: {error:#}");
        }
        Ok(())
    }

    /// Claim the space `id` at the hub, with `ticket`, or for a `takeover`
    /// of it, and the number the hub keeps for it, if any.
    async fn claim_at_hub(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (ticket, takeover): (Option<&MoveTicket>, bool),
    ) -> Result<Option<SpaceNumber>> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.record_space_claim(&own, id, (ticket, takeover)).await;
        }
        let call = Call::Claim {
            space: id.clone(),
            ticket: ticket.cloned(),
            takeover,
        };
        match self.through_hub(call).await? {
            Reply::Claimed(number) => Ok(number),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// Settle this machine's move `ticket` of the space `id` to `machine`,
    /// whose arrival it could not learn from that machine: whether that
    /// machine claimed the space; when it did not, its claims with the
    /// ticket are refused from then on. Fails while the hub cannot be
    /// asked, which leaves the move unsettled.
    pub async fn settle_move(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        machine: &MemberId,
        ticket: &MoveTicket,
    ) -> Result<bool> {
        if self.is_hub(daemon) {
            return self.record_settled_move(id, machine, ticket).await;
        }
        let call = Call::Settle {
            space: id.clone(),
            machine: machine.clone(),
            ticket: ticket.clone(),
        };
        match self.through_hub(call).await? {
            Reply::Settled(claimed) => Ok(claimed),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// The other machine the hub lists the space `id` on; none while this
    /// machine claims the space, whose import it retries, and on a machine
    /// that is not the hub and joined none.
    pub(crate) async fn owner_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<SpaceOwner>> {
        let (this, owner) = if self.is_hub(daemon) {
            let own = self.own_member().await?;
            let owner = self.local_space_owner(daemon, id, &own).await?;
            (own, owner)
        } else {
            let Some(joined) = self.store.read(|db| membership::load(db)).await? else {
                return Ok(None);
            };
            let owner = match self.through_hub(Call::Owner { space: id.clone() }).await? {
                Reply::Owner(owner) => owner,
                reply => return Err(anyhow!("the hub answered with an unexpected {reply:?}")),
            };
            (joined.membership.member, owner)
        };
        Ok(owner.filter(|owner| owner.machine.id != this))
    }
}

#[cfg(test)]
mod tests;
