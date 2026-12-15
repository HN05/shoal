//! Whom an alert reaches. Every alert takes this decision.
use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use shoal_daemon_base::callers::reach::Need;

use anyhow::bail;
use shoal_store::tree::{self, OwnAgents, Receiver};

use crate::{
    alerts::{NewAlert, Sent},
    daemon::PassedUp,
    model::Space,
    notifications::Source,
    repository::Selector,
    scope::Caller,
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;

/// Where an alert sent down goes.
pub enum Route<'a> {
    /// To the space `selector` names.
    Space(&'a SpaceSelector),
    /// To every space with an agent that `caller`'s scope reaches but
    /// its own, of `repository` when it names one.
    All {
        caller: &'a Caller,
        repository: Option<&'a Selector>,
    },
}

/// Whom an alert reaches.
pub enum Recipients {
    /// The coordinator on this machine: a space's agent, or space 0, which
    /// stands for the user.
    Coordinator(SpaceId),
    /// The first space above on another machine, which passes it on to the
    /// coordinator there.
    Above(SpaceId),
    /// The agents of these spaces, each with who reads it.
    Spaces(Vec<(Space, Reader)>),
}

/// Who reads an alert queued for a space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    /// Its running agent, now.
    Now,
    /// Its agent, once it next runs.
    OnStart,
    /// No agent, until one starts there.
    Nobody,
}

impl Coordination {
    /// Queue `alert` about the space it names for its coordinator: the
    /// nearest party above it with an agent, which receives what arrived
    /// once a queued restore starts it, or space 0, which ends every walk
    /// up; or, once the tree goes on above this machine, the nearest on the
    /// machines above, which the event passes up to. An alert that names no
    /// space goes to space 0. `for_user` says space 0 takes it, which it then
    /// also does if the coordinator's space goes before its agent reads it.
    /// Space 0 takes what its coordinator could not, as when that
    /// coordinator's alerts are full. Returns where it went; fails only
    /// when space 0 could not take it either.
    pub async fn send_up_alert(
        &self,
        daemon: &dyn Daemon,
        alert: NewAlert,
        for_user: bool,
        source: Source,
    ) -> Result<Sent> {
        let told = match alert.about.id.clone() {
            Some(id) => (self.tell_above(daemon, &id, alert.clone(), for_user, source)).await,
            None => (self.alert_party(daemon, &SpaceId::root(), alert.clone(), for_user)).await,
        };
        match told {
            Ok(sent) => Ok(sent),
            Err(error) => {
                crate::log!("alert not sent up, so space 0 takes it: {error:#}");
                (self.alert_party(daemon, &SpaceId::root(), alert, for_user)).await
            }
        }
    }

    /// Queue Shoal's `alert` as [`Self::send_up_alert`] does, for an
    /// operation it must not fail: a failure is logged.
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

    /// Where what goes to the nearest party from the space `from` up goes,
    /// counting `from` itself: to a party here, or to the machine that runs
    /// `from` or the first space above it this machine has not.
    pub async fn party_from(&self, daemon: &dyn Daemon, from: &SpaceId) -> Result<Receiver> {
        let (id, agents) = (from.clone(), daemon.agents().tracked_agents().await);
        (self.store)
            .read(move |db| {
                if !id.is_root() && tree::space_ref_of(db.state(), &id).is_none() {
                    return Ok(Receiver::Elsewhere(id));
                }
                tree::receiver_from(db, &id, &agents)
            })
            .await
    }

    /// Queue Shoal's `alert` for `receiver`, which [`Self::party_from`]
    /// found; space 0 takes it as the user's.
    pub async fn alert_receiver(
        &self,
        daemon: &dyn Daemon,
        receiver: Receiver,
        alert: NewAlert,
    ) -> Result<Sent> {
        match receiver {
            Receiver::Here(party) => {
                let for_user = party.is_root();
                self.alert_party(daemon, &party, alert, for_user).await
            }
            Receiver::Elsewhere(above) => {
                (self.pass_up_alert(daemon, above, alert, false).await)?;
                Ok(Sent {
                    passed_up: true,
                    ..Sent::default()
                })
            }
        }
    }

    /// Queue `alert` for the coordinator of the space `id`, as
    /// [`Self::tell_coordinator`] does.
    async fn tell_above(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        alert: NewAlert,
        for_user: bool,
        source: Source,
    ) -> Result<Sent> {
        match self.route_up(daemon, id, source).await? {
            Recipients::Coordinator(party) => {
                self.alert_party(daemon, &party, alert, for_user).await
            }
            Recipients::Above(above) => {
                (self.pass_up_alert(daemon, above, alert, for_user).await)?;
                Ok(Sent {
                    passed_up: true,
                    ..Sent::default()
                })
            }
            Recipients::Spaces(_) => bail!("an alert sent up reaches one party"),
        }
    }

    /// Queue `alert` for the party `party` here, as
    /// [`crate::daemon::Messages::alert_party`] does; where it went.
    async fn alert_party(
        &self,
        daemon: &dyn Daemon,
        party: &SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> Result<Sent> {
        let id = daemon
            .messages()
            .alert_party(party, alert, for_user)
            .await?;
        Ok(Sent {
            user: party.is_root() && id.is_some(),
            alerts: id.into_iter().collect(),
            ..Sent::default()
        })
    }

    /// Pass `alert`, about the space it names, up to the space `above`,
    /// which another machine runs, with the records of its files.
    async fn pass_up_alert(
        &self,
        daemon: &dyn Daemon,
        above: SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> Result<()> {
        let (Some(name), Some(id)) = (&alert.about.name, &alert.about.id) else {
            bail!("an alert passed up names its space");
        };
        let mut files = daemon.files().sent_files(alert.attachments.clone()).await?;
        files.extend(alert.relayed.iter().cloned());
        let event = PassedUp {
            name,
            space: id,
            kind: alert.kind,
            for_user,
            message: alert.whole_message(),
            agent: None,
            files: &files,
        };
        // Boxed: on the hub, an event for its own machine's space comes back
        // here when no space there takes it.
        Box::pin(daemon.relay().pass_up(above, event)).await
    }

    /// Whom an alert sent down along `route` reaches.
    pub async fn route(&self, daemon: &dyn Daemon, route: Route<'_>) -> Result<Recipients> {
        match route {
            Route::Space(selector) => {
                let space = daemon.spaces().space(selector).await?;
                let reader = Self::reader(&daemon.agents().own_agents().await?, &space.id);
                Ok(Recipients::Spaces(vec![(space, reader)]))
            }
            Route::All { caller, repository } => {
                let below = self.reach(daemon, caller, Need::Below).await?;
                let spaces = self
                    .agents_within(
                        daemon,
                        repository,
                        below.root.as_ref(),
                        Some(&caller.space_id),
                    )
                    .await?;
                Ok(Recipients::Spaces(spaces))
            }
        }
    }

    /// Whom an alert sent up from the space `from`, about an event from
    /// `source`, reaches: the nearest party above it with an agent, here or
    /// on another machine, or else space 0, which stands for the user. An
    /// agent's event in a space without an agent of its own comes from the
    /// party that acts there, its coordinator, and goes on to the party
    /// above that one.
    pub async fn route_up(
        &self,
        daemon: &dyn Daemon,
        from: &SpaceId,
        source: Source,
    ) -> Result<Recipients> {
        let (id, agents) = (from.clone(), daemon.agents().tracked_agents().await);
        let found = (self.store)
            .read(move |db| receiver(db, &id, source, &agents))
            .await?;
        Ok(match found {
            Found::Receiver(Receiver::Here(party)) => Recipients::Coordinator(party),
            Found::Receiver(Receiver::Elsewhere(above)) => Recipients::Above(above),
            Found::PastElsewhere => {
                // The first space above with an agent on the machines above
                // acts in it.
                let above = daemon.hub().deciders_elsewhere(from, false).await;
                match above.into_iter().nth(1) {
                    Some(above) => Recipients::Above(above),
                    None => Recipients::Coordinator(SpaceId::root()),
                }
            }
        })
    }

    /// The spaces with an agent, each with its [`Reader`], by name: those
    /// [`Self::spaces_within`] `below` lists, but `sender` and the spaces
    /// being removed, of `repository` when it names one.
    async fn agents_within(
        &self,
        daemon: &dyn Daemon,
        repository: Option<&Selector>,
        below: Option<&SpaceId>,
        sender: Option<&SpaceId>,
    ) -> Result<Vec<(Space, Reader)>> {
        let repository = match repository {
            Some(repository) => Some(
                daemon
                    .repositories()
                    .repository(repository.clone())
                    .await?
                    .id,
            ),
            None => None,
        };
        let mut spaces = daemon.spaces().spaces_within(below).await?;
        spaces.retain(|space| self.addressed(daemon, space, repository.as_ref(), sender));
        spaces.sort_by(|a, b| a.name.cmp(&b.name));
        let agents = daemon.agents().own_agents().await?;
        Ok((spaces.into_iter())
            .map(|space| {
                let reader = Self::reader(&agents, &space.id);
                (space, reader)
            })
            .filter(|(_, reader)| *reader != Reader::Nobody)
            .collect())
    }

    /// Whether an alert to every agent from `sender`, of `repository` when
    /// it names one, goes to `space`: one of that repository, but the
    /// sender's own, that no removal is taking.
    fn addressed(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        repository: Option<&RepositoryId>,
        sender: Option<&SpaceId>,
    ) -> bool {
        Some(&space.id) != sender
            && repository.is_none_or(|repository| Some(repository) == space.repository_id())
            && !daemon.spaces().being_removed(space)
    }

    /// Who reads an alert queued for the space `id`, given the spaces with
    /// `agents` of their own: its agent runs connected, or is reattaching,
    /// stopped, queued or waiting for its restore, or the space has none.
    fn reader(agents: &OwnAgents, id: &SpaceId) -> Reader {
        if agents.runs(id) {
            Reader::Now
        } else if agents.has(id) {
            Reader::OnStart
        } else {
            Reader::Nobody
        }
    }
}

/// Where an event sent up from a space goes, as the store finds it.
enum Found {
    /// To this receiver.
    Receiver(Receiver),
    /// Past the party that acts in the space, which runs on another machine.
    PastElsewhere,
}

/// The coordinator of the space `id` for an event from `source`, as
/// [`Coordination::route_up`] finds it.
fn receiver(
    db: &shoal_store::Read<'_>,
    id: &SpaceId,
    source: Source,
    agents: &tree::TrackedAgents,
) -> Result<Found> {
    let receiver = tree::receiver_above(db, id, agents)?;
    if source == Source::Daemon || crate::coordinators::has_running_agent(db, id, agents)? {
        return Ok(Found::Receiver(receiver));
    }
    Ok(match receiver {
        Receiver::Here(acting) => Found::Receiver(tree::receiver_above(db, &acting, agents)?),
        Receiver::Elsewhere(_) => Found::PastElsewhere,
    })
}

#[cfg(test)]
mod tests;
