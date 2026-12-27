use crate::{Coordination, daemon::Daemon};
use shoal_daemon_base::callers::reach::{Need, Question};
use shoal_daemon_base::notifications::{chosen, merged};
use shoal_daemon_base::permitted_actions::Action;
use std::collections::BTreeMap;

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

pub fn users_alerts() -> Action {
    Action::new(PermissionKey::Notifications, "the user's alerts")
}

impl Coordination {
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
                let id = daemon.spaces().select_space_id(&space).await?;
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
        let reach = self.reach(daemon, caller, Need::Control).await?;
        let readable = |recipient: Option<&SpaceId>| match recipient {
            None => user,
            Some(recipient) => reach.takes(recipient),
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

    /// A check, which takes no approval, so a listing that repeats it changes
    /// nothing.
    pub async fn reads_users_alerts(&self, daemon: &dyn Daemon, caller: &Caller) -> bool {
        (self.check_action(daemon, caller, users_alerts()).await).is_ok()
    }

    /// Alerts routed by their space, or listed here, are marked only while
    /// their space is here.
    pub async fn mark_alerts_read(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        alerts: Vec<MarkedAlert>,
        elsewhere: BTreeMap<MemberId, Vec<MarkedAlert>>,
        on: Option<MarkedOn>,
    ) -> Result<()> {
        match on {
            None => (self.mark_here(daemon, caller, alerts, elsewhere, None)).await,
            Some(MarkedOn::Space(space)) => {
                drop(daemon.spaces().space(&space).await?);
                (self.mark_here(daemon, caller, alerts, elsewhere, None)).await
            }
            Some(MarkedOn::Listed(ListedOn {
                space,
                machine: None,
            })) => {
                super::listed_here(daemon, &space).await?;
                let marked = self.mark_here(daemon, caller, alerts, elsewhere, Some(&space));
                let marked = marked.await;
                super::still_listed_here(marked, &space)
            }
            Some(MarkedOn::Listed(ListedOn {
                space,
                machine: Some(machine),
            })) => {
                mark_listed_elsewhere(daemon, caller, &machine, space, alerts).await?;
                (self.mark_here(daemon, caller, Vec::new(), elsewhere, None)).await
            }
        }
    }

    async fn mark_here(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        alerts: Vec<MarkedAlert>,
        elsewhere: BTreeMap<MemberId, Vec<MarkedAlert>>,
        on: Option<&SpaceId>,
    ) -> Result<()> {
        let recipients = recipients(&self.store.state(), &alerts, on);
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

    /// The other machines delete theirs too, now or once they connect,
    /// leaving any they recorded since.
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

/// Each alert with the space it is for, none for the user's.
fn kept_alerts(db: &Read<'_>) -> Result<Vec<(Option<SpaceId>, Alert)>> {
    let every = shoal_daemon_base::alerts::every(db.state());
    let recipients = every.iter().map(|received| received.recipient().cloned());
    let recipients: Vec<Option<SpaceId>> = recipients.collect();
    let shown = super::shown(db, every)?;
    Ok(recipients.into_iter().zip(shown).collect())
}

/// The recipient each alert is marked for, none for the user: the space `on`,
/// or without one the user, or else the one space that has it. An alert that
/// is gone, or whose number a newer alert took since, is left out.
fn recipients(
    state: &State,
    alerts: &[MarkedAlert],
    on: Option<&SpaceId>,
) -> Vec<(MarkedAlert, Option<SpaceId>)> {
    let found = alerts.iter().filter_map(|marked| {
        let received = match on {
            Some(space) => shoal_daemon_base::alerts::received(state, marked.id, Some(space)),
            None => shoal_daemon_base::alerts::received(state, marked.id, None).or_else(|| {
                let receipts = shoal_daemon_base::alerts::receipts(state, marked.id);
                <[_; 1]>::try_from(receipts).ok().map(|[only]| only)
            }),
        }?;
        (received.seq == marked.seq).then(|| (*marked, received.recipient().cloned()))
    });
    found.collect()
}
