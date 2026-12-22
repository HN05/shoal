use anyhow::{Context, Result, bail};
use futures_util::future::BoxFuture;
use shoal_daemon_base::alerts::{self, About, NewAlert, Refused};
use shoal_daemon_base::notifications::Alerted;
use shoal_daemon_base::signals::Wake;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::AlertKind;
use shoal_store::tree::{Receiver, TrackedAgents};
use shoal_store::{Read, State, Write};

use super::StandIn;
use crate::daemon::{AlertRecords, Alerts};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    pub agent: Option<SpaceId>,
    pub about: Option<SpaceId>,
    pub kind: AlertKind,
    pub message: String,
}

impl Alerts for StandIn {
    fn tell_space<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, bool> {
        let runs = self.agents.lock().unwrap().contains(id);
        if runs {
            self.told.lock().unwrap().push(Told {
                agent: Some(id.clone()),
                about: None,
                kind,
                message,
            });
        }
        Box::pin(async move { runs })
    }

    fn notify_about(&self, about: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()> {
        self.told.lock().unwrap().push(Told {
            agent: None,
            about: about.id,
            kind,
            message,
        });
        Box::pin(async {})
    }
}

/// Records each alert in the writer's transaction where the tree of this
/// machine sends it: a space's for its agent, unless the space is among
/// those `refusing`, and its coordinator's for the nearest space above
/// whose agent the daemon tracks, or else for the user.
#[derive(Default)]
pub struct KeptAlerts {
    pub refusing: std::collections::HashSet<SpaceId>,
}

impl AlertRecords for KeptAlerts {
    fn queue_alert_in(&self, tx: &Write<'_>, id: &SpaceId, alert: &NewAlert) -> Result<()> {
        alerts::insert(tx, Some(id), alert, false).map(drop)
    }

    fn offer_alert_in(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        alert: &NewAlert,
    ) -> Result<Result<Alerted, Refused>> {
        if self.refusing.contains(id) {
            return Ok(Err(Refused::Full));
        }
        alerts::insert(tx, Some(id), alert, false)?;
        Ok(Ok(Alerted {
            wakes: Wake::Messages.into(),
            user: false,
        }))
    }

    fn tell_coordinator_in(
        &self,
        tx: &Write<'_>,
        agents: &TrackedAgents,
        alert: &NewAlert,
        for_user: bool,
    ) -> Result<Alerted> {
        let id = alert
            .about
            .id
            .as_ref()
            .context("the alert names its space")?;
        match self.coordinator_of(&tx.read(), id, agents)? {
            Receiver::Here(party) if party.is_root() => {
                if for_user {
                    alerts::insert(tx, None, alert, true)?;
                }
                Ok(Alerted {
                    user: for_user,
                    ..Alerted::default()
                })
            }
            Receiver::Here(party) => {
                alerts::insert(tx, Some(&party), alert, for_user)?;
                Ok(Alerted {
                    wakes: Wake::Messages.into(),
                    user: false,
                })
            }
            Receiver::Elsewhere(above) => bail!("the stand-in reaches no machine of {above}"),
        }
    }

    fn coordinator_of(
        &self,
        db: &Read<'_>,
        id: &SpaceId,
        agents: &TrackedAgents,
    ) -> Result<Receiver> {
        shoal_store::tree::receiver_above(db, id, agents)
    }
}

/// The alerts `state` keeps for the space `recipient`, or for the user
/// without one, oldest first, each by its kind, the space it names and its
/// message.
pub fn kept(
    state: &State,
    recipient: Option<&SpaceId>,
) -> Vec<(AlertKind, Option<SpaceId>, String)> {
    (alerts::of_recipient(state, recipient).into_iter())
        .map(|kept| {
            (
                kept.kind(),
                kept.space_id.clone(),
                kept.message().to_owned(),
            )
        })
        .collect()
}
