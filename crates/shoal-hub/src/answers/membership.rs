use anyhow::{Result, anyhow};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{
    Member, Overview, Revoked,
    link::{Call, Reply},
    pairing::Pairing,
};

use crate::{
    Hub, alerts,
    daemon::Daemon,
    directory, members, packages,
    refusal::{Reason, Refusal},
    session::unexpected,
    time::UnixTime,
};

impl Hub {
    pub(super) async fn admitted_member(&self, id: &MemberId) -> Result<Member> {
        let own = self.hub_identity().await?.public.clone();
        match members::find(&self.store.state(), id, &own) {
            Some(recorded) if recorded.revoked_at.is_none() => Ok(recorded.member),
            _ => Err(anyhow!("the hub revoked this machine's credential")),
        }
    }

    pub(crate) async fn local_hub_overview(&self, daemon: &dyn Daemon) -> Result<Overview> {
        self.own_member().await?;
        let own = self.hub_identity().await?.public.clone();
        let now = UnixTime::now();
        let state = self.store.state();
        let (mut members, revoked) = (
            members::list(&state, &own),
            members::revoked(&state, &own, now),
        );
        let connected = self.links.connected();
        for member in &mut members {
            member.connected = member.hub || connected.contains(&member.id);
            if member.hub {
                member.version = Some(env!("CARGO_PKG_VERSION").into());
                member.last_seen = None;
            }
        }
        self.with_availability(&mut members).await?;
        self.with_capacity(&mut members);
        Ok(Overview {
            listener: self.hub_listener(daemon),
            members,
            revoked,
            rollout: crate::rollouts::recorded(&self.store.state()),
        })
    }

    pub(crate) async fn revoke_member(
        &self,
        selector: &str,
        caller: Option<&MemberId>,
    ) -> Result<Revoked> {
        let own = self.hub_identity().await?.public.clone();
        let selector = selector.to_owned();
        let (revoked, follow_ups) = self
            .store
            .write(move |tx| {
                let member = members::select(&tx.state(), &selector, &own)?;
                if member.hub {
                    return Err(Refusal::new(
                        Reason::NotReady,
                        "the hub's own machine holds no credential; set [machine.hub] enabled = false to end the hub role",
                    )
                    .into());
                }
                members::revoke(tx, &member.id)?;
                directory::forget(tx, &member.id)?;
                alerts::forget(tx, &member.id)?;
                crate::queue::forget(tx, &member.id)?;
                crate::replica::forget(tx, &member.id);
                let follow_ups = crate::packages::handovers::claims::forget(tx, &member.id)?;
                packages::forget_dark(tx, &member.id)?;
                packages::revoked(tx, &member.id)?;
                crate::pool::forget(tx, &member.id)?;
                let fetched = crate::value_fetches::of(&tx.state(), &member.id);
                Ok((Revoked { member, fetched }, follow_ups))
            })
            .await?;
        self.follow_up(follow_ups);
        if caller != Some(&revoked.member.id) {
            self.links.stop(&revoked.member.id);
        }
        self.alerts_dropped(&revoked.member.id);
        self.replica_changed();
        self.limit_relay.forget(&revoked.member.id);
        self.delete_ended_packages().await;
        Ok(revoked)
    }

    pub(super) async fn release_member(&self, id: &MemberId) -> Result<()> {
        let member = id.clone();
        let follow_ups = self
            .store
            .write(move |tx| {
                members::revoke(tx, &member)?;
                directory::forget(tx, &member)?;
                alerts::forget(tx, &member)?;
                crate::queue::forget(tx, &member)?;
                crate::replica::forget(tx, &member);
                let follow_ups = crate::packages::handovers::claims::forget(tx, &member)?;
                packages::forget_dark(tx, &member)?;
                packages::revoked(tx, &member)?;
                Ok(follow_ups)
            })
            .await?;
        self.follow_up(follow_ups);
        self.alerts_dropped(id);
        self.replica_changed();
        self.limit_relay.forget(id);
        self.delete_ended_packages().await;
        Ok(())
    }

    pub async fn hub_pairing(&self, daemon: &dyn Daemon) -> Result<Pairing> {
        if self.is_hub(daemon) {
            return self.issue_pairing(daemon).await;
        }
        match self.through_hub(Call::Pair).await? {
            Reply::Pairing(pairing) => Ok(pairing),
            reply => Err(unexpected(reply)),
        }
    }

    pub async fn revoke_hub_member(
        &self,
        daemon: &dyn Daemon,
        selector: String,
    ) -> Result<Revoked> {
        if self.is_hub(daemon) {
            return self.revoke_member(&selector, None).await;
        }
        match self.through_hub(Call::Revoke { member: selector }).await? {
            Reply::Revoked(revoked) => Ok(revoked),
            reply => Err(unexpected(reply)),
        }
    }
}
