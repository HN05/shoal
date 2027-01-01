use shoal_ids::space_ids::SpaceId;
use shoal_store::{Read, State, Write};

use anyhow::Result;

use futures_util::future::BoxFuture;
use shoal_interface_derive::interface;
use tokio::sync::watch;

pub use crate::alerts::About;
use crate::alerts::{self, NewAlert};
use crate::log;
use crate::store::Store;
pub use audience::{Audience, gives_way};
pub use machine::{hearing, owner_and, tell_machine_in, work_stopped};
use shoal_ids::member_ids::MemberId;
pub use shoal_protocol::alerts::{Alert, AlertKind, Cleared, Sent};
#[cfg(any(test, feature = "test-support"))]
pub use user_alone::UserAlone;

use shoal_protocol::{
    alerts::{AlertCursor, MarkedAlert},
    hub::alerts::{AlertCopies, AlertMarks},
};

trait AlertKindExt {
    fn collapses(self) -> bool;
}

impl AlertKindExt for AlertKind {
    fn collapses(self) -> bool {
        !matches!(
            self,
            Self::ConfigIgnored
                | Self::LoadWarning
                | Self::AgentExited
                | Self::AgentStopped
                | Self::AgentResumed
                | Self::SpaceRemoved
                | Self::CachesEmptied
                | Self::ResultsDeleted
                | Self::HookFailed
                | Self::QueueStarted
                | Self::QueueFailed
                | Self::StartFailed
                | Self::RemovalFailed
        )
    }
}

pub struct Recorded {
    pub id: i64,
    pub new: bool,
}

/// Callers wake watchers with [`Notifications::recorded`] after committing a
/// new one.
pub fn insert(tx: &Write<'_>, alert: &NewAlert) -> Result<Recorded> {
    let alert = &*alert.owners_copy();
    if let Some(id) = alerts::delivered(&tx.state(), alert) {
        return Ok(Recorded { id, new: false });
    }
    let recorded = insert_new(tx, alert)?;
    alerts::record_delivery(tx, alert, recorded.id);
    Ok(recorded)
}

fn insert_new(tx: &Write<'_>, alert: &NewAlert) -> Result<Recorded> {
    if alert.kind.collapses()
        && let Some(id) = identical_unread(&tx.state(), alert)
    {
        return Ok(Recorded { id, new: false });
    }
    let id = alerts::insert(tx, None, alert, false)?;
    Ok(Recorded { id, new: true })
}

fn identical_unread(state: &State, alert: &NewAlert) -> Option<i64> {
    let identical = (alerts::unread_of(state, None).into_iter()).find(|kept| {
        kept.says(alert)
            && kept.subject() == alert.about.subject.as_deref()
            && kept.attachments() == alert.attachments
    });
    identical.map(|kept| kept.id)
}

pub fn retract(tx: &Write<'_>, space_id: &SpaceId, kind: AlertKind, message: &str) -> bool {
    let state = tx.state();
    let retracted = (alerts::unread_of(&state, None).into_iter()).filter(|kept| {
        kept.space_id.as_ref() == Some(space_id) && kept.kind() == kind && kept.message() == message
    });
    alerts::delete_for(tx, None, retracted.map(|kept| kept.id))
}

pub fn retract_about(tx: &Write<'_>, kind: AlertKind, subject: &str) -> bool {
    let state = tx.state();
    let retracted = (alerts::unread_of(&state, None).into_iter())
        .filter(|kept| kept.kind() == kind && kept.subject() == Some(subject));
    alerts::delete_for(tx, None, retracted.map(|kept| kept.id))
}

#[must_use]
#[derive(Debug, Default, PartialEq)]
pub struct Alerted {
    pub wakes: crate::signals::Wakes,
    pub user: bool,
}

#[interface]
pub trait Coordinators: Send + Sync {
    fn tell<'a>(
        &'a self,
        alert: NewAlert,
        for_user: bool,
        source: Source,
    ) -> BoxFuture<'a, Result<Sent>>;

    fn tell_machine(&self, alert: NewAlert) -> BoxFuture<'_, Result<Sent>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Daemon,
    Agent,
}

pub struct Notifications {
    store: Store,
    changed: watch::Sender<u64>,
    elsewhere: std::sync::Mutex<elsewhere::Elsewhere>,
}

impl Notifications {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            changed: watch::channel(0).0,
            elsewhere: Default::default(),
        }
    }

    pub fn recorded(&self) {
        self.changed.send_modify(|changes| *changes += 1);
    }

    pub fn watch(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    pub async fn take_copies(&self, copies: AlertCopies) -> Result<()> {
        let highest = {
            let mut elsewhere = self.elsewhere.lock().unwrap();
            elsewhere.take(copies);
            elsewhere.highest()
        };
        self.recorded();
        if let Some(highest) = highest {
            (self.store)
                .write(move |tx| {
                    alerts::numbering::saw(tx, highest);
                    Ok(())
                })
                .await?;
        }
        Ok(())
    }

    pub async fn take_marks(&self, marks: AlertMarks) -> Result<()> {
        if marks.is_empty() {
            return Ok(());
        }
        (self.store)
            .write(move |tx| {
                for marked in &marks.read {
                    alerts::mark_read(tx, None, *marked);
                }
                let state = tx.state();
                let deleted = (marks.deleted.iter()).filter(|marked| users_at(&state, marked));
                alerts::delete_for(tx, None, deleted.map(|marked| marked.id));
                Ok(())
            })
            .await?;
        self.recorded();
        Ok(())
    }

    pub fn mark_copies(&self, machine: &MemberId, marks: &AlertMarks) {
        self.elsewhere.lock().unwrap().mark(machine, marks);
        self.recorded();
    }

    pub fn copy(&self, id: i64) -> Option<Alert> {
        let elsewhere = self.elsewhere.lock().unwrap();
        let numbered = || elsewhere.alerts().filter(|alert| alert.id == id);
        let mut unread = numbered().filter(|alert| !alert.read);
        unread.next().or_else(|| numbered().next()).cloned()
    }

    pub fn forget_copies(&self) {
        self.elsewhere.lock().unwrap().clear();
        self.recorded();
    }

    pub fn copies(&self) -> Vec<Alert> {
        let elsewhere = self.elsewhere.lock().unwrap();
        elsewhere.alerts().cloned().collect()
    }

    pub async fn notify(&self, coordinators: &dyn Coordinators, alert: NewAlert) {
        if let Err(error) = self.record(coordinators, alert).await {
            log!("notification not recorded: {error:#}");
        }
    }

    pub async fn record(&self, coordinators: &dyn Coordinators, alert: NewAlert) -> Result<Sent> {
        match Audience::of(&alert) {
            Audience::Coordinator(source) => coordinators.tell(alert, true, source).await,
            Audience::Machine => coordinators.tell_machine(alert).await,
            Audience::User => Ok(Sent {
                alerts: vec![self.record_for_user(alert).await?],
                user: true,
                ..Sent::default()
            }),
        }
    }

    pub async fn notify_user(&self, alert: NewAlert) {
        if let Err(error) = self.record_for_user(alert).await {
            log!("notification not recorded: {error:#}");
        }
    }

    pub async fn record_for_user(&self, alert: NewAlert) -> Result<i64> {
        let recorded = self.store.write(move |tx| insert(tx, &alert)).await?;
        if recorded.new {
            self.recorded();
        }
        Ok(recorded.id)
    }

    pub async fn list(&self, unread_only: bool, limit: u32) -> Result<Vec<Alert>> {
        let here = self
            .store
            .read(move |db| {
                let users = alerts::of_recipient(db.state(), None).into_iter();
                let listed = users.filter(|kept| !unread_only || !kept.read);
                let listed = chosen(listed.collect(), unread_only, limit);
                alerts::shown(db, listed)
            })
            .await?;
        let elsewhere = self.copies().into_iter();
        let merged = merged(here, elsewhere.filter(|alert| !unread_only || !alert.read));
        Ok(chosen(merged, unread_only, limit))
    }

    pub async fn after(
        &self,
        after: &AlertCursor,
        limit: u32,
        recorded_on: Option<&shoal_protocol::hub::Location>,
    ) -> Result<Vec<Alert>> {
        let since = after.here;
        let here = self
            .store
            .read(move |db| {
                let users = alerts::of_recipient(db.state(), None).into_iter();
                let unread = users.filter(|kept| !kept.read && kept.seq > since);
                alerts::shown(db, chosen(unread.collect(), true, limit))
            })
            .await?;
        let elsewhere = self.copies().into_iter();
        let unread = elsewhere.filter(|alert| !alert.read && !after.passed(alert));
        let mut selected = merged(here, unread);
        if let Some(machine) = recorded_on {
            selected.retain(|alert| alert.recorded_on(machine));
        }
        let ordered = in_each_machines_order(selected);
        Ok(chosen(ordered, true, limit))
    }

    pub async fn unread(&self) -> Result<u64> {
        let here = alerts::unread_of(&self.store.state(), None).len() as u64;
        let elsewhere = self.elsewhere.lock().unwrap();
        Ok(here + elsewhere.alerts().filter(|alert| !alert.read).count() as u64)
    }

    pub async fn unread_of_space(&self, space_id: &SpaceId) -> Result<u64> {
        let state = self.store.state();
        let unread = alerts::unread_of(&state, None).into_iter();
        let about = unread.filter(|kept| kept.space_id.as_ref() == Some(space_id));
        Ok(about.count() as u64)
    }

    pub async fn mark_read(&self, alerts: Vec<MarkedAlert>) -> Result<()> {
        self.store
            .write(move |tx| {
                for marked in alerts {
                    alerts::mark_read(tx, None, marked);
                }
                Ok(())
            })
            .await
    }

    pub async fn clear(&self) -> Result<Cleared> {
        self.store
            .write(|tx| {
                let state = tx.state();
                let users = alerts::of_recipient(&state, None);
                let cleared = users.len() as u64;
                alerts::delete_for(tx, None, users.into_iter().map(|kept| kept.id));
                Ok(Cleared { cleared })
            })
            .await
    }
}

pub fn kept(db: &Read<'_>) -> Result<Vec<Alert>> {
    alerts::shown(db, alerts::of_recipient(db.state(), None))
}

fn users_at(state: &State, marked: &MarkedAlert) -> bool {
    alerts::received(state, marked.id, None).is_some_and(|kept| kept.seq == marked.seq)
}

pub fn merged(here: Vec<Alert>, elsewhere: impl Iterator<Item = Alert>) -> Vec<Alert> {
    let mut merged: Vec<Alert> = here.into_iter().chain(elsewhere).collect();
    merged.sort_by(|a, b| {
        let key = |alert: &Alert| {
            let machine = alert.machine.as_ref().map(|machine| machine.id.clone());
            (alert.created_at, machine, alert.seq)
        };
        key(a).cmp(&key(b))
    });
    merged
}

/// A change of a machine's clock breaks that machine's own order, so this
/// restores it: a follow that stops partway then passes none of a machine's
/// places it did not deliver.
fn in_each_machines_order(mut alerts: Vec<Alert>) -> Vec<Alert> {
    let machine = |alert: &Alert| alert.machine.as_ref().map(|machine| machine.id.clone());
    let mut places: std::collections::BTreeMap<Option<MemberId>, Vec<usize>> = Default::default();
    for (place, alert) in alerts.iter().enumerate() {
        places.entry(machine(alert)).or_default().push(place);
    }
    for places in places.values() {
        let mut taken: Vec<Alert> = places.iter().map(|&place| alerts[place].clone()).collect();
        taken.sort_by_key(|alert| alert.seq);
        for (&place, alert) in places.iter().zip(taken) {
            alerts[place] = alert;
        }
    }
    alerts
}

pub fn chosen<T>(mut alerts: Vec<T>, unread_only: bool, limit: u32) -> Vec<T> {
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    match unread_only {
        true => alerts.truncate(limit),
        false => {
            let start = alerts.len().saturating_sub(limit);
            alerts.drain(..start);
        }
    }
    alerts
}

mod audience;
mod elsewhere;
mod machine;
mod retention;
#[cfg(any(test, feature = "test-support"))]
mod user_alone;

#[cfg(test)]
mod tests;
