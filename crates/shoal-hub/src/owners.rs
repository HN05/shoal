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
use crate::{Hub, daemon::Daemon, log};

#[derive(Debug)]
pub enum ClaimFailure {
    Refused(anyhow::Error),
    /// The call never reached the hub, which took no claim and decided
    /// nothing.
    Unreachable(anyhow::Error),
    /// The hub may have taken it, as when its answer never came.
    Unknown(anyhow::Error),
}

impl ClaimFailure {
    fn of(error: anyhow::Error) -> Self {
        match (
            error.is::<session::Unanswered>(),
            session::never_heard(&error),
        ) {
            (true, _) => Self::Unknown(error),
            (false, true) => Self::Unreachable(error),
            (false, false) => Self::Refused(error),
        }
    }
}

impl Hub {
    /// A hub that cannot be asked lets it, and a space
    /// then on two machines shows as a conflict once both report it. A
    /// machine that last reported the space moved away runs it no longer,
    /// though the hub lists it there until that machine reports its end.
    pub async fn refuse_live_elsewhere(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        let owner = match self.owner_elsewhere(daemon, id).await {
            Ok(owner) => owner,
            Err(error) => {
                log!("hub: could not ask which machine has space {id}: {error:#}");
                None
            }
        };
        match owner {
            None
            | Some(SpaceOwner {
                moved_away: true, ..
            }) => Ok(()),
            Some(SpaceOwner { machine, space, .. }) => {
                let name = &machine.name;
                bail!(
                    "space {space} runs on machine {name}; to have it here, run shoal move {space} --machine with this machine's name, or keep it there and copy it as a new space with shoal start --copy {space}"
                )
            }
        }
    }

    /// A hub that cannot be asked takes no claim, and the restore goes on.
    pub async fn claim_restored(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        if !self.is_hub(daemon) && membership::load(&self.store.state()).is_none() {
            return Ok(());
        }
        let claimed = self.claim_restore_at_hub(daemon, id).await;
        match self.keep_claim(id, claimed).await {
            Err(ClaimFailure::Refused(error)) => Err(error.context("the hub took no claim of it")),
            result => self.finish_import_claim(id, result).await,
        }
    }

    async fn claim_restore_at_hub(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<(Option<SpaceNumber>, u64)> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.record_restore_claim(&own, id).await;
        }
        self.claim_through_hub(Call::ClaimRestored { space: id.clone() })
            .await
    }

    pub async fn claim_space(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        if !self.is_hub(daemon) && membership::load(&self.store.state()).is_none() {
            return Ok(());
        }
        let claimed = self.claim_at_hub(daemon, id, (None, None)).await;
        let result = self.keep_claim(id, claimed).await;
        self.finish_import_claim(id, result).await
    }

    async fn finish_import_claim(
        &self,
        id: &SpaceId,
        result: Result<(), ClaimFailure>,
    ) -> Result<()> {
        match result {
            Ok(()) => Ok(()),
            Err(ClaimFailure::Refused(error)) => {
                log!("hub: could not claim space {id}: {error:#}");
                Ok(())
            }
            Err(ClaimFailure::Unreachable(error) | ClaimFailure::Unknown(error)) => {
                log!("hub: could not claim space {id}, which this machine restores: {error:#}");
                self.defer_restore_claim(id.clone()).await
            }
        }
    }

    /// A claim whose answer never came may stand.
    pub async fn claim_moved(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        ticket: &MoveTicket,
    ) -> Result<(), ClaimFailure> {
        let claimed = self.claim_at_hub(daemon, id, (Some(ticket), None)).await;
        self.keep_claim(id, claimed).await
    }

    /// A claim whose answer never came may stand.
    pub async fn claim_taken_over(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        package_sequence: u64,
    ) -> Result<(), ClaimFailure> {
        let claimed = self
            .claim_at_hub(daemon, id, (None, Some(package_sequence)))
            .await;
        self.keep_claim(id, claimed).await
    }

    async fn keep_claim(
        &self,
        id: &SpaceId,
        claimed: Result<(Option<SpaceNumber>, u64)>,
    ) -> Result<(), ClaimFailure> {
        let (number, notice_floor) = claimed.map_err(ClaimFailure::of)?;
        if notice_floor > crate::notices::floor(&self.store.state()) {
            self.store
                .write(move |tx| {
                    crate::notices::observe(tx, notice_floor);
                    Ok(())
                })
                .await
                .map_err(ClaimFailure::Unknown)?;
        }
        if let Some(number) = number
            && let Err(error) = self.keep_imported_number(id, number).await
        {
            log!("hub: could not keep the number of space {id}: {error:#}");
        }
        Ok(())
    }

    async fn claim_at_hub(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (ticket, takeover_through): (Option<&MoveTicket>, Option<u64>),
    ) -> Result<(Option<SpaceNumber>, u64)> {
        let last_issued_notice = crate::notices::floor(&self.store.state());
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self
                .record_space_claim(&own, id, (ticket, takeover_through), last_issued_notice)
                .await;
        }
        let call = Call::Claim {
            space: id.clone(),
            ticket: ticket.cloned(),
            takeover_through,
            last_issued_notice,
        };
        self.claim_through_hub(call).await
    }

    async fn claim_through_hub(&self, call: Call) -> Result<(Option<SpaceNumber>, u64)> {
        match self.through_hub(call).await? {
            Reply::Claimed {
                number,
                notice_floor,
            } => Ok((number, notice_floor)),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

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
            let Some(joined) = membership::load(&self.store.state()) else {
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
