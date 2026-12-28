use crate::{Coordination, daemon::Daemon};
use anyhow::Result;

use shoal_store::Read;
use shoal_store::tree::{self, OwnAgents, Receiver, TrackedAgents};

use super::up::Up;
use crate::{
    alerts::{NewAlert, Sent},
    model::Space,
    notifications::Source,
};
use shoal_daemon_base::notifications::{hearing, owner_and};
use shoal_ids::space_ids::SpaceId;

pub enum Recipients {
    Coordinator(SpaceId),
    Above(SpaceId),
    Spaces(Vec<(Space, Reader)>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    Now,
    OnStart,
    Nobody,
}

impl Coordination {
    /// Send `alert` up as [`super::send_up_in`] does, in a transaction of
    /// its own.
    pub async fn send_up_alert(
        &self,
        daemon: &dyn Daemon,
        alert: NewAlert,
        for_user: bool,
        source: Source,
    ) -> Result<Sent> {
        let agents = daemon.agents().tracked_agents().await;
        let records = self.records.clone();
        let up = Up {
            alert,
            for_user,
            source,
        };
        let (sent, follow_ups) = (self.store)
            .write(move |tx| super::send_up_in(tx, &*records, &agents, up))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(sent)
    }

    /// Record `alert` as [`super::tell_machine_in`] does, in a transaction
    /// of its own.
    pub async fn tell_machine(&self, daemon: &dyn Daemon, alert: NewAlert) -> Result<Sent> {
        let agents = daemon.agents().tracked_agents().await;
        self.tell_machine_and(daemon, agents, alert).await
    }

    /// [`Self::tell_machine`] with the `agents` that ran as the event began,
    /// for one that stopped them.
    pub async fn tell_machine_and(
        &self,
        daemon: &dyn Daemon,
        agents: TrackedAgents,
        alert: NewAlert,
    ) -> Result<Sent> {
        if hearing(&self.store.state(), &alert, &owner_and(agents.spaces())).is_empty() {
            return Ok(Sent::default());
        }
        let records = self.records.clone();
        let (sent, alerted) = (self.store)
            .write(move |tx| super::tell_machine_in(tx, &*records, &agents, &alert))
            .await?;
        self.follow_up(daemon, alerted.into()).await;
        Ok(sent)
    }

    /// A failure is logged, for an operation the alert must not fail.
    pub async fn tell_coordinator(
        &self,
        daemon: &dyn Daemon,
        alert: NewAlert,
        for_user: bool,
        source: Source,
    ) -> Sent {
        match self.send_up_alert(daemon, alert, for_user, source).await {
            Ok(sent) => sent,
            Err(error) => {
                crate::log!("notification not recorded: {error:#}");
                Sent::default()
            }
        }
    }

    pub async fn party_from(&self, daemon: &dyn Daemon, from: &SpaceId) -> Result<Receiver> {
        let (id, agents) = (from.clone(), daemon.agents().tracked_agents().await);
        (self.store)
            .read(move |db| party_from_in(db, &id, &agents))
            .await
    }

    pub async fn alert_receiver(
        &self,
        daemon: &dyn Daemon,
        receiver: Receiver,
        alert: NewAlert,
    ) -> Result<Sent> {
        let records = self.records.clone();
        let (sent, follow_ups) = (self.store)
            .write(move |tx| super::alert_receiver_in(tx, &*records, receiver, &alert))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(sent)
    }

    /// An agent's event in a space without an agent of its own comes from the
    /// party that acts there, its coordinator, and goes on to the party above
    /// that one.
    pub async fn route_up(
        &self,
        daemon: &dyn Daemon,
        from: &SpaceId,
        source: Source,
    ) -> Result<Recipients> {
        let (id, agents) = (from.clone(), daemon.agents().tracked_agents().await);
        let found = (self.store)
            .read(move |db| super::up::nearest_up(db, &id, source, &agents))
            .await?;
        Ok(match found {
            (Receiver::Here(party), _) => Recipients::Coordinator(party),
            (Receiver::Elsewhere(above), false) => Recipients::Above(above),
            (Receiver::Elsewhere(_), true) => {
                // The first space above with an agent on the machines above
                // acts in it.
                let above =
                    (daemon.hub().deciders_elsewhere(from, false).await).unwrap_or_else(|error| {
                        crate::log!("alert goes by this machine's spaces: {error:#}");
                        Vec::new()
                    });
                match above.into_iter().nth(1) {
                    Some(above) => Recipients::Above(above),
                    None => Recipients::Coordinator(SpaceId::root()),
                }
            }
        })
    }

    pub(super) fn reader(agents: &OwnAgents, id: &SpaceId) -> Reader {
        if agents.runs(id) {
            Reader::Now
        } else if agents.has(id) {
            Reader::OnStart
        } else {
            Reader::Nobody
        }
    }
}

/// The party that receives what the space `from` sends up, as the tracked
/// `agents` decide. A space this machine has no record of runs on another
/// machine, which finds its receiver there.
pub fn party_from_in(db: &Read<'_>, from: &SpaceId, agents: &TrackedAgents) -> Result<Receiver> {
    if !from.is_root() && tree::space_ref_of(db.state(), from).is_none() {
        return Ok(Receiver::Elsewhere(from.clone()));
    }
    tree::receiver_from(db, from, agents)
}

#[cfg(test)]
mod tests;
