//! Reading and clearing alerts.
use crate::{Coordination, daemon::Daemon};
use shoal_daemon_base::callers::reach::Question;
use shoal_daemon_base::notifications::{chosen, merged};
use shoal_daemon_base::permitted_actions::Action;
use std::collections::{BTreeMap, HashSet};

use anyhow::{Result, ensure};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::{Cleared, ListedOn, MarkedAlert, MarkedOn},
    hub::alerts::AlertMarks,
    protocol::{AlertMethod, AlertsFor, Operation},
    space_names::SpaceSelector,
};
use shoal_store::{Read, State};

use super::Alert;
use crate::{config::permissions::PermissionKey, scope::Caller};

/// What reading the user's alerts takes from a scoped caller.
pub fn users_alerts() -> Action {
    Action::new(PermissionKey::Notifications, "the user's alerts")
}

impl Coordination {
    /// The alerts for `to`, oldest first: the oldest unread ones when
    /// `unread_only`, otherwise the newest `limit`. Every recipient's are
    /// those of the spaces `caller`'s scope reaches, with the user's when
    /// it may read them.
    pub async fn alerts_for(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        to: AlertsFor,
        unread_only: bool,
        limit: u32,
    ) -> Result<Vec<Alert>> {
        let kept = self.store.read(kept_alerts).await?;
        (self.listed_alerts(daemon, caller, (to, unread_only, limit), None, kept)).await
    }

    /// [`Self::alerts_for`], of `kept`, this machine's alerts in the order
    /// it recorded them, each with the space it is for, none for the
    /// user's.
    pub async fn listed_alerts(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        (to, unread_only, limit): (AlertsFor, bool, u32),
        recorded_on: Option<&shoal_protocol::hub::Location>,
        kept: Vec<(Option<SpaceId>, Alert)>,
    ) -> Result<Vec<Alert>> {
        let shown = |alert: &Alert| {
            (!unread_only || !alert.read)
                && recorded_on.is_none_or(|machine| alert.recorded_on(machine))
        };
        let kept = kept.into_iter().filter(|(_, alert)| shown(alert));
        match to {
            AlertsFor::User => {
                let here = kept.filter(|(recipient, _)| recipient.is_none());
                let here = chosen(here.map(|(_, alert)| alert).collect(), unread_only, limit);
                let elsewhere = self.notifications.copies().into_iter().filter(shown);
                return Ok(chosen(merged(here, elsewhere), unread_only, limit));
            }
            AlertsFor::Space { space } => {
                let id = daemon.spaces().space(&space).await?.id;
                let here = kept.filter(|(recipient, _)| recipient.as_ref() == Some(&id));
                return Ok(chosen(
                    here.map(|(_, alert)| alert).collect(),
                    unread_only,
                    limit,
                ));
            }
            AlertsFor::Every => {}
        }
        let user = self.reads_users_alerts(daemon, caller).await;
        let reached: Option<HashSet<SpaceId>> = (self
            .reached_spaces(daemon, caller, Question::Control)
            .await?)
            .map(|spaces| spaces.into_iter().collect());
        let readable = |recipient: Option<&SpaceId>| match recipient {
            None => user,
            Some(recipient) => reached.as_ref().is_none_or(|ids| ids.contains(recipient)),
        };
        let here = kept.filter(|(recipient, _)| readable(recipient.as_ref()));
        let here = here.map(|(_, alert)| alert).collect();
        let copies = match user {
            true => self.notifications.copies(),
            false => Vec::new(),
        };
        let elsewhere = copies.into_iter().filter(shown);
        Ok(chosen(merged(here, elsewhere), unread_only, limit))
    }

    /// Whether `caller` may read the user's alerts, as its `notifications`
    /// permission allows. A check, which takes no approval, so a listing
    /// that repeats it changes nothing.
    pub async fn reads_users_alerts(&self, daemon: &dyn Daemon, caller: &Caller) -> bool {
        (self.check_action(daemon, caller, users_alerts()).await).is_ok()
    }

    /// Mark exactly the alerts read that `alerts` name, on the machine
    /// `on` names, which keeps them: of this machine's, the user's, as
    /// `caller` may read them, and those for the agents of the spaces its
    /// scope reaches, whose agents then do not receive them again; and
    /// those to the user that `elsewhere` numbers for each other machine
    /// that keeps them, which the hub passes on to it. Alerts routed by
    /// their space, or listed here, are marked only while their space is
    /// here.
    pub async fn mark_alerts_read(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        alerts: Vec<MarkedAlert>,
        elsewhere: BTreeMap<MemberId, Vec<MarkedAlert>>,
        on: Option<MarkedOn>,
    ) -> Result<()> {
        match on {
            None => self.mark_here(daemon, caller, alerts, elsewhere).await,
            Some(MarkedOn::Space(space)) => {
                drop(daemon.spaces().space(&space).await?);
                self.mark_here(daemon, caller, alerts, elsewhere).await
            }
            Some(MarkedOn::Listed(ListedOn {
                space,
                machine: None,
            })) => {
                super::listed_here(daemon, &space).await?;
                let marked = self.mark_here(daemon, caller, alerts, elsewhere).await;
                super::still_listed_here(marked, &space)
            }
            Some(MarkedOn::Listed(ListedOn {
                space,
                machine: Some(machine),
            })) => {
                mark_listed_elsewhere(daemon, caller, &machine, space, alerts).await?;
                self.mark_here(daemon, caller, Vec::new(), elsewhere).await
            }
        }
    }

    /// Mark exactly the alerts read that `alerts` name of this machine's,
    /// and those to the user that `elsewhere` numbers for each other
    /// machine, as [`Self::mark_alerts_read`] says.
    async fn mark_here(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        alerts: Vec<MarkedAlert>,
        elsewhere: BTreeMap<MemberId, Vec<MarkedAlert>>,
    ) -> Result<()> {
        let recipients = recipients(&self.store.state(), &alerts);
        let mut users = Vec::new();
        let mut spaces: BTreeMap<SpaceId, Vec<MarkedAlert>> = BTreeMap::new();
        for (marked, recipient) in recipients {
            match recipient {
                None => users.push(marked),
                Some(space) => spaces.entry(space).or_default().push(marked),
            }
        }
        if !users.is_empty() || !elsewhere.is_empty() {
            self.authorize_action(daemon, caller, users_alerts())
                .await?;
        }
        for space in spaces.keys() {
            ensure!(
                self.reaches(daemon, caller, space, Question::Control)
                    .await?,
                "scoped processes read only the alerts of their own space and those below it"
            );
        }
        if !users.is_empty() {
            self.notifications.mark_read(users).await?;
        }
        for (machine, read) in elsewhere {
            let marks = AlertMarks {
                read,
                ..AlertMarks::default()
            };
            self.mark_elsewhere(daemon, &machine, marks).await?;
        }
        for (space, ids) in spaces {
            (daemon
                .messages()
                .mark_messages_delivered(&SpaceSelector::id(&space), ids))
            .await?;
        }
        Ok(())
    }

    /// Delete every alert to the user this machine knows of, read or not:
    /// its own, and the other machines' as the hub last sent them, which
    /// those machines delete too, now or once they connect, leaving any
    /// they recorded since.
    pub async fn clear_users_alerts(&self, daemon: &dyn Daemon) -> Result<Cleared> {
        let mut cleared = self.notifications.clear().await?;
        let mut elsewhere: BTreeMap<MemberId, Vec<MarkedAlert>> = BTreeMap::new();
        for alert in self.notifications.copies() {
            if let Some(machine) = &alert.machine {
                let marked = MarkedAlert::of(&alert);
                elsewhere
                    .entry(machine.id.clone())
                    .or_default()
                    .push(marked);
            }
        }
        for (machine, deleted) in elsewhere {
            cleared.cleared += deleted.len() as u64;
            let marks = AlertMarks {
                deleted,
                ..AlertMarks::default()
            };
            self.mark_elsewhere(daemon, &machine, marks).await?;
        }
        Ok(cleared)
    }

    /// Mark the alerts `read` read that the machine `machine` keeps, as a
    /// follow that delivered them names them.
    pub async fn mark_copies_read(
        &self,
        daemon: &dyn Daemon,
        machine: &MemberId,
        read: Vec<MarkedAlert>,
    ) -> Result<()> {
        let marks = AlertMarks {
            read,
            ..AlertMarks::default()
        };
        self.mark_elsewhere(daemon, machine, marks).await
    }

    /// Take `marks` of `machine`'s alerts into this machine's copies at
    /// once, and send them to the hub.
    async fn mark_elsewhere(
        &self,
        daemon: &dyn Daemon,
        machine: &MemberId,
        marks: AlertMarks,
    ) -> Result<()> {
        self.notifications.mark_copies(machine, &marks);
        daemon.relay().mark_alerts_elsewhere(machine, marks).await
    }
}

/// Mark `alerts`, which the machine `machine` listed of the space `space`'s
/// alerts, read as `caller` on that machine, where they are its own.
async fn mark_listed_elsewhere(
    daemon: &dyn Daemon,
    caller: &Caller,
    machine: &MemberId,
    space: SpaceId,
    alerts: Vec<MarkedAlert>,
) -> Result<()> {
    let marks = AlertMethod::MarkAlertsRead {
        alerts,
        elsewhere: BTreeMap::new(),
        on: Some(MarkedOn::Listed(ListedOn {
            space,
            machine: None,
        })),
    };
    let operation = Operation::Alert(marks);
    <()>::try_from(
        daemon
            .relay()
            .ask_member(machine, operation, caller)
            .await?,
    )
}

/// Every alert `db` keeps, in the order this machine recorded them, each
/// with the space it is for, none for the user's.
fn kept_alerts(db: &Read<'_>) -> Result<Vec<(Option<SpaceId>, Alert)>> {
    let every = shoal_daemon_base::alerts::every(db.state());
    let recipients = every.iter().map(|kept| kept.recipient().cloned());
    let recipients: Vec<Option<SpaceId>> = recipients.collect();
    let shown = super::shown(db, every)?;
    Ok(recipients.into_iter().zip(shown).collect())
}

/// The space each of `alerts` is for, none for the user; an alert that is
/// gone, or whose number a newer alert took since, is left out.
fn recipients(state: &State, alerts: &[MarkedAlert]) -> Vec<(MarkedAlert, Option<SpaceId>)> {
    let found = alerts.iter().filter_map(|marked| {
        let kept = shoal_daemon_base::alerts::get(state, marked.id)?;
        (kept.seq == marked.seq).then(|| (*marked, kept.recipient().cloned()))
    });
    found.collect()
}
