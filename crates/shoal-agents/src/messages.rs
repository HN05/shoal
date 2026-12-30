//! Alerts for a space's agent. `docs/design/coordination.md` says how they
//! reach it.
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use anyhow::Result;

use crate::{
    Agents,
    daemon::{Daemon, Records},
    follow_ups::FollowUps,
};
use shoal_daemon_base::alerts::{self, About, AlertKind, NewAlert, Refused, Unread};
use shoal_daemon_base::notifications::Recorded;
use shoal_daemon_base::signals::Wake;
use shoal_protocol::{alerts::MarkedAlert, space_names::SpaceSelector};

mod settle;
mod store;

pub use settle::SettleClock;
pub(crate) use store::wake_for_sent;
pub use store::{
    agent_alert_unread, ensure_holders_fit, every_unread, hand_to_user, party_alert_unread,
    user_alert_unread, waking_unread,
};

/// Which unread alerts that wake an agent wait for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakingUnread {
    Nothing,
    /// Only Shoal's notices that answer nothing: the one it left the agent
    /// when it stopped it because its space was blocked, which starts the
    /// turn of its restore, and its reminder that the agent stays idle.
    /// Neither restores a blocked agent.
    Notices,
    /// An alert besides those notices.
    Alerts,
}

/// An alert queued for a space's agent: its ID, and whether queueing it
/// changed what the agent receives rather than finding it unread already.
#[derive(Debug, Clone, Copy)]
pub struct Queued {
    pub id: i64,
    pub new: bool,
}

impl Queued {
    pub(crate) fn recorded(self) -> Recorded {
        let Self { id, new } = self;
        Recorded { id, new }
    }

    /// What queueing it leaves to do: wake the waits for alerts when it
    /// changed what the agent receives.
    fn follow_ups(self) -> FollowUps {
        FollowUps::wake_if(self.new, Wake::Messages)
    }
}

/// Records the copies of the files an alert attaches among the attached
/// files of the space it goes to, by its ID, in the transaction that
/// queues it.
pub type RecordCopies = dyn Fn(&Write<'_>, &SpaceId) -> Result<()> + Send;

/// Queue Shoal's alert of `kind`, about no other space, for the agent of
/// the space `id` in the caller's transaction, as
/// [`Agents::queue_alert`] queues one, for a caller that decides in the
/// same transaction whether to send it. An identical unread alert leaves
/// nothing to follow.
pub fn queue_shoal_message(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &SpaceId,
    kind: AlertKind,
    message: &str,
) -> Result<FollowUps> {
    let alert = NewAlert::shoal(kind, About::default(), message.to_owned());
    Ok(queue_in(tx, records, id, &alert)?.follow_ups())
}

/// Queue `alert`, whose files another space's files already keep, for the
/// agent of the space `id` in the caller's transaction, waking an idle
/// agent when it wakes, as [`Agents::queue_alert`] queues one. The
/// caller's subsystem wakes the waits for alerts after committing, when it
/// is `new`.
pub fn queue_in(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &SpaceId,
    alert: &NewAlert,
) -> Result<Queued> {
    store::insert(tx, records, id, alert, false, None)
}

/// Queue `alert` as [`queue_in`] does, `for_user` when the user receives
/// it should the space go before its agent reads it, or say why the space
/// refuses it, recording nothing.
pub fn offer_in(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &SpaceId,
    alert: &NewAlert,
    for_user: bool,
) -> Result<Result<Queued, Refused>> {
    store::offer(tx, records, id, alert, for_user, None)
}

impl Agents {
    /// Queue `alert`, whose files the daemon copied into the space's
    /// attached files, which `record` records in the transaction that
    /// queues it, for the agent of the space `id`. Returns the alert's ID.
    pub async fn queue_copied(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &SpaceId,
        alert: NewAlert,
        record: Box<RecordCopies>,
    ) -> Result<i64> {
        self.queue(daemon, id, alert, false, Some(record)).await
    }

    /// Queue `alert` for the agent of the space `id`, whose files another
    /// space's files already keep; `for_user` says the user receives it if
    /// the space goes before its agent reads it. A space whose agent is not
    /// running receives it once its agent starts. It reads the space as
    /// recorded, stopping no chat, so a caller holding the approval
    /// announcement claim may queue one. Returns the alert's ID.
    pub async fn queue_alert(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> Result<i64> {
        self.queue(daemon, id, alert, for_user, None).await
    }

    /// Queue `alert`, sent up, for the party `id`: a space's agent, as
    /// [`Self::queue_alert`] does, or space 0, which records it as the
    /// user's alert when it is `for_user` and takes nothing else. Returns
    /// the alert's ID, none where the party took nothing.
    pub async fn alert_party(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> Result<Option<i64>> {
        match (id.is_root(), for_user) {
            (false, _) => self
                .queue_alert(daemon, id, alert, for_user)
                .await
                .map(Some),
            (true, true) => self.notifications.record_for_user(alert).await.map(Some),
            (true, false) => Ok(None),
        }
    }

    /// Queue Shoal's alert of `kind`, about no other space, for the agent
    /// of the space `id`, waking it as `kind` does by default.
    pub async fn queue_agent_message(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &SpaceId,
        kind: AlertKind,
        message: String,
    ) -> Result<()> {
        let alert = NewAlert::shoal(kind, About::default(), message);
        self.queue(daemon, id, alert, false, None).await?;
        Ok(())
    }

    /// Queue `alert` for the agent of the space `id` with the files it
    /// `copied`, then wake the waits for it. Returns the alert's ID.
    async fn queue(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &SpaceId,
        alert: NewAlert,
        for_user: bool,
        copied: Option<Box<RecordCopies>>,
    ) -> Result<i64> {
        let (id, records) = (id.to_owned(), self.records.clone());
        let (alert_id, follow_ups) = self
            .store
            .write(move |tx| {
                let copied = copied.as_deref();
                let queued = store::insert(tx, &*records, &id, &alert, for_user, copied)?;
                Ok((queued.id, queued.follow_ups()))
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(alert_id)
    }

    /// The unread messages of the space `selector` names, oldest first.
    /// They stay unread until delivered.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn agent_messages(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Vec<shoal_daemon_base::alerts::Alert>> {
        let id = daemon.spaces().select_space_id(selector).await?;
        Ok(self.unread_messages(&id).await?.alerts)
    }

    /// The unread messages of the space `id`, oldest first, and whether one
    /// of them wakes an idle agent.
    pub async fn unread_messages(&self, id: &SpaceId) -> Result<Unread> {
        let id = id.to_owned();
        self.store.read(move |db| store::unread(db, &id)).await
    }

    /// Acknowledge what the agent of the space `selector` names received:
    /// the item updates of `deliveries`, the alerts `messages` and the
    /// leftover processes `leftovers` it was told of. Item updates go first:
    /// a failure then leaves both to be delivered again, while deleted
    /// messages could not be.
    pub async fn acknowledge_delivery(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        deliveries: Vec<String>,
        messages: Vec<MarkedAlert>,
        leftovers: &[u32],
    ) -> Result<()> {
        daemon
            .links()
            .acknowledge_item_updates(selector, deliveries)
            .await?;
        (self.mark_agent_messages_delivered(daemon, selector, messages)).await?;
        daemon
            .processes()
            .acknowledge_leftovers(selector, leftovers)
            .await
    }

    /// Mark exactly these alerts read once the agent of the space
    /// `selector` names has received them.
    pub async fn mark_agent_messages_delivered(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        alerts: Vec<MarkedAlert>,
    ) -> Result<()> {
        let space = daemon.spaces().select_space_id(selector).await?;
        let follow_ups = (self.store)
            .write(move |tx| mark_delivered(tx, &space, alerts))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }
}

/// Mark `alerts` read once the agent of the space `space` has received
/// them; the idle agent's waits then read what it has left.
fn mark_delivered(tx: &Write<'_>, space: &SpaceId, alerts: Vec<MarkedAlert>) -> Result<FollowUps> {
    for alert in alerts {
        alerts::mark_read(tx, Some(space), alert);
    }
    Ok(FollowUps::wake(Wake::Agents))
}

#[cfg(test)]
mod tests;
