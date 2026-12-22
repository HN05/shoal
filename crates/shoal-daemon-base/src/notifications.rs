//! The alerts the user receives. Recording one of Shoal's own never fails
//! the operation that caused it.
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
use shoal_ids::member_ids::MemberId;
pub use shoal_protocol::alerts::{Alert, AlertKind, Cleared, Sent};

/// The recipient of an alert to the user: space 0, which stands for them.
use shoal_protocol::{
    alerts::{AlertCursor, MarkedAlert},
    hub::alerts::{AlertCopies, AlertMarks},
};

/// Operations on the client type [`AlertKind`] that only the `shoal` command uses.
trait AlertKindExt {
    /// Whether this event goes up the tree to the space's coordinator,
    /// rather than to the user alone, and from whom.
    fn coordination(self) -> Option<Source>;

    /// Polled operations repeat identical events every retry or sweep, and
    /// agents may repeat a message; those collapse into one unread
    /// notification; completed events remain distinct.
    fn collapses(self) -> bool;
}

impl AlertKindExt for AlertKind {
    fn coordination(self) -> Option<Source> {
        match self {
            Self::AgentExited
            | Self::AgentStopped
            | Self::TurnFailed
            | Self::StartWarned
            | Self::IssueShared
            | Self::StartFailed
            | Self::PreparationFailed => Some(Source::Daemon),
            Self::Message | Self::SpaceDone | Self::SpaceBlocked => Some(Source::Agent),
            _ => None,
        }
    }

    fn collapses(self) -> bool {
        !matches!(
            self,
            Self::ConfigIgnored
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

/// A recorded notification, and whether recording added it rather than
/// collapsing it into an identical unread one.
pub struct Recorded {
    pub id: i64,
    pub new: bool,
}

/// Record `alert` for the user in the caller's transaction, once for the
/// delivery it comes by. Callers wake watchers with
/// [`Notifications::recorded`] after committing a new one.
pub fn insert(tx: &Write<'_>, alert: &NewAlert) -> Result<Recorded> {
    if let Some(id) = alerts::delivered(&tx.state(), alert) {
        return Ok(Recorded { id, new: false });
    }
    let recorded = insert_new(tx, alert)?;
    alerts::record_delivery(tx, alert, recorded.id);
    Ok(recorded)
}

/// Record `alert` for the user, or collapse it into an identical unread
/// one.
fn insert_new(tx: &Write<'_>, alert: &NewAlert) -> Result<Recorded> {
    if alert.kind.collapses()
        && let Some(id) = identical_unread(&tx.state(), alert)
    {
        return Ok(Recorded { id, new: false });
    }
    let id = alerts::insert(tx, None, alert, false)?;
    Ok(Recorded { id, new: true })
}

/// The ID of an unread alert to the user identical to `alert`.
fn identical_unread(state: &State, alert: &NewAlert) -> Option<i64> {
    let candidates = (alerts::unread_of(state, None).into_iter())
        .filter(|kept| kept.says(alert) && kept.subject() == alert.about.subject.as_deref())
        .map(|kept| (kept.id, ()))
        .collect();
    let identical = alerts::attaching_same(state, alert, candidates);
    identical.map(|(id, ())| id)
}

/// Delete the unread notification of `kind` recording `message` for the
/// space `space_id`, so the user is not shown an event that no longer
/// applies. Returns whether there was one.
pub fn retract(tx: &Write<'_>, space_id: &SpaceId, kind: AlertKind, message: &str) -> bool {
    let retracted = (alerts::unread_of(&tx.state(), None).into_iter()).filter(|kept| {
        kept.space_id.as_ref() == Some(space_id) && kept.kind() == kind && kept.message() == message
    });
    alerts::delete(tx, retracted.map(|kept| kept.id))
}

/// Delete the unread notification of `kind` about the request `subject`.
/// Returns whether there was one.
pub fn retract_about(tx: &Write<'_>, kind: AlertKind, subject: &str) -> bool {
    let retracted = (alerts::unread_of(&tx.state(), None).into_iter())
        .filter(|kept| kept.kind() == kind && kept.subject() == Some(subject));
    alerts::delete(tx, retracted.map(|kept| kept.id))
}

/// Who an alert of Shoal's goes to: the coordinator of the space it names,
/// as an event from `Some` source, when its kind goes up the tree, or else
/// the user alone.
pub fn goes_up(alert: &NewAlert) -> Option<Source> {
    alert
        .kind
        .coordination()
        .filter(|_| alert.about.name.is_some())
}

/// What follows an alert recorded in the transaction of another change,
/// once that change commits.
#[must_use]
#[derive(Debug, Default, PartialEq)]
pub struct Alerted {
    /// Such as the messages of the agent that took it, or the hub's outbox.
    pub wakes: crate::signals::Wakes,
    /// Whether space 0 took a new alert, for [`Notifications::recorded`].
    pub user: bool,
}

/// What tells a space's coordinator, the nearest party above it with an
/// agent, which space 0, the user, ends, about an event.
#[interface]
pub trait Coordinators: Send + Sync {
    /// Queue `alert` for the coordinator of the space it names; `for_user`
    /// says space 0 takes it, which it then also does if the coordinator's
    /// space goes before its agent reads it. Returns where it went; fails
    /// only when space 0 could not take it either.
    fn tell<'a>(
        &'a self,
        alert: NewAlert,
        for_user: bool,
        source: Source,
    ) -> BoxFuture<'a, Result<Sent>>;
}

/// What caused an event a coordinator may receive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The daemon, about the workspace's agent, such as its exit.
    Daemon,
    /// A process acting in the workspace, such as `shoal send`.
    Agent,
}

/// The notifications recorded for the user, the other joined machines'
/// alerts to the user as the hub last sent them, and the watchers waiting
/// for new ones.
pub struct Notifications {
    store: Store,
    /// Changes whenever an alert to the user is recorded here or another
    /// machine's change.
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

    /// Wake `shoal alert list --follow` for an alert recorded in a
    /// transaction of another change.
    pub fn recorded(&self) {
        self.changed.send_modify(|changes| *changes += 1);
    }

    /// Follow the changes of the user's alerts.
    pub fn watch(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// Take the other machines' alerts to the user the hub sent, so a new
    /// alert numbered here past its spares passes theirs.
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

    /// Read and delete, as `marks` says, the alerts to the user this
    /// machine keeps that another machine read or cleared.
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
                alerts::delete(tx, deleted.map(|marked| marked.id));
                Ok(())
            })
            .await?;
        self.recorded();
        Ok(())
    }

    /// Read or clear, as `marks` says, this machine's copies of the alerts
    /// `machine` keeps, until the hub sends what that machine did.
    pub fn mark_copies(&self, machine: &MemberId, marks: &AlertMarks) {
        self.elsewhere.lock().unwrap().mark(machine, marks);
        self.recorded();
    }

    /// This machine's copy of another machine's alert `id`: the unread one,
    /// which alone holds the number, else a read one.
    pub fn copy(&self, id: i64) -> Option<Alert> {
        let elsewhere = self.elsewhere.lock().unwrap();
        let numbered = || elsewhere.alerts().filter(|alert| alert.id == id);
        let mut unread = numbered().filter(|alert| !alert.read);
        unread.next().or_else(|| numbered().next()).cloned()
    }

    /// Forget the other machines' alerts, as once this machine leaves its
    /// hub.
    pub fn forget_copies(&self) {
        self.elsewhere.lock().unwrap().clear();
        self.recorded();
    }

    /// The other machines' alerts to the user, as the hub last sent them.
    pub fn copies(&self) -> Vec<Alert> {
        let elsewhere = self.elsewhere.lock().unwrap();
        elsewhere.alerts().cloned().collect()
    }

    /// Tell the coordinator of the space `alert` names about it. Failures
    /// are logged, never returned: an alert of Shoal's must not fail the
    /// operation it describes.
    pub async fn notify(&self, coordinators: &dyn Coordinators, alert: NewAlert) {
        if let Err(error) = self.record(coordinators, alert).await {
            log!("notification not recorded: {error:#}");
        }
    }

    /// Tell the coordinator of the space `alert` names about it, when its
    /// kind goes up the tree, or else record it for the user, whom space 0
    /// stands for; where it went. A coordinating agent receives the files
    /// the space sent as the alert's attached files.
    pub async fn record(&self, coordinators: &dyn Coordinators, alert: NewAlert) -> Result<Sent> {
        if let Some(source) = goes_up(&alert) {
            return coordinators.tell(alert, true, source).await;
        }
        let id = self.record_for_user(alert).await?;
        Ok(Sent {
            alerts: vec![id],
            user: true,
            ..Sent::default()
        })
    }

    /// Record `alert` for the user whatever space above the space it names
    /// has an agent, as when its coordinator's machine stays offline. A
    /// failure is logged.
    pub async fn notify_user(&self, alert: NewAlert) {
        if let Err(error) = self.record_for_user(alert).await {
            log!("notification not recorded: {error:#}");
        }
    }

    pub async fn record_disk_recovery(&self, machine: String) -> Result<()> {
        let alert = NewAlert::shoal(
            AlertKind::LoadWarning,
            About::default(),
            format!("Disk space recovered on {machine}"),
        );
        // Each recovery must commit a write even if the previous notice is unread.
        self.store
            .write(move |tx| alerts::insert(tx, None, &alert, false))
            .await?;
        self.recorded();
        Ok(())
    }

    /// Record `alert` for the user, wake watchers when it is new, and return
    /// its ID.
    pub async fn record_for_user(&self, alert: NewAlert) -> Result<i64> {
        let recorded = self.store.write(move |tx| insert(tx, &alert)).await?;
        if recorded.new {
            self.recorded();
        }
        Ok(recorded.id)
    }

    /// This machine's and the other machines' alerts to the user, in the
    /// order they were recorded. `unread_only` gives the oldest unread
    /// ones, so a backlog is shown in order across calls; otherwise the
    /// newest `limit`.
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

    /// The unread alerts to the user that `after` has not passed, this
    /// machine's and the other machines', oldest first.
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

    /// How many alerts to the user are unread, this machine's and the
    /// other machines'.
    pub async fn unread(&self) -> Result<u64> {
        let here = alerts::unread_of(&self.store.state(), None).len() as u64;
        let elsewhere = self.elsewhere.lock().unwrap();
        Ok(here + elsewhere.alerts().filter(|alert| !alert.read).count() as u64)
    }

    /// Unread notifications about the workspace or chat `space_id`.
    pub async fn unread_of_space(&self, space_id: &SpaceId) -> Result<u64> {
        let unread = alerts::unread_of(&self.store.state(), None).into_iter();
        let about = unread.filter(|kept| kept.space_id.as_ref() == Some(space_id));
        Ok(about.count() as u64)
    }

    /// Mark exactly these notifications as shown.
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

    /// Delete every notification, read or not. Places keep increasing, so a
    /// following stream's cursor still sees later ones.
    pub async fn clear(&self) -> Result<Cleared> {
        self.store
            .write(|tx| {
                let state = tx.state();
                let users = alerts::of_recipient(&state, None);
                let cleared = users.len() as u64;
                alerts::delete(tx, users.into_iter().map(|kept| kept.id));
                Ok(Cleared { cleared })
            })
            .await
    }
}

/// Every alert to the user this machine keeps, in the order it recorded
/// them.
pub fn kept(db: &Read<'_>) -> Result<Vec<Alert>> {
    alerts::shown(db, alerts::of_recipient(db.state(), None))
}

/// Whether `marked` names the user's alert at its place.
fn users_at(state: &State, marked: &MarkedAlert) -> bool {
    alerts::get(state, marked.id)
        .is_some_and(|kept| kept.seq == marked.seq && kept.recipient().is_none())
}

/// `here` and `elsewhere` in the order they were recorded.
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

/// `alerts`, in the order they come, but each machine's in its own order,
/// which a change of a machine's clock breaks, so a follow that stops
/// partway passes none of a machine's places it did not deliver.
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

/// Of `alerts`, in order, the oldest `limit` when `unread_only`, so a
/// backlog is shown in order across calls, otherwise the newest `limit`.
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

mod elsewhere;
mod retention;

#[cfg(test)]
mod tests;
