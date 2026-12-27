use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

pub use shoal_daemon_base::alerts::{
    About, Alert, AlertKind, NewAlert, Sender, Sent, ensure_tells, rebase_attachments, shown,
};

use shoal_protocol::files::SentFile;

pub const WROTE_IN_CHAT: &str = "The agent wrote in its chat; attach to its session to read it.";

mod departures;
mod machine;
mod reading;
mod returning;
mod routing;
mod sending;
mod sets;
mod telling;
mod up;
mod withdrawal;

pub use machine::tell_machine_in;
pub use reading::users_alerts;
pub use routing::{Reader, Recipients, party_from_in};
pub use sending::{Outgoing, sent_alert};
pub use sending::{recipient, send_with_files};
pub use telling::tell_space_in;
pub use up::{
    Up, alert_receiver_in, daemon_event_receiver, notify_in, send_up_alerted, send_up_in,
};

/// The machine a space moved to places its alerts in an order of its own. The
/// refusal names no absent space, so the request goes to no other machine.
async fn listed_here(daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
    match daemon.spaces().find_space(id).await? {
        Some(_) => Ok(()),
        None => Err(left_listing(id)),
    }
}

/// A refusal that names the absent space would send the request on to the
/// machine the space moved to.
fn still_listed_here<T>(acted: Result<T>, id: &SpaceId) -> Result<T> {
    acted.map_err(
        |error| match crate::refusal::Refusal::absent_space(&error) {
            Some(_) => left_listing(id),
            None => error,
        },
    )
}

fn left_listing(id: &SpaceId) -> anyhow::Error {
    anyhow::anyhow!("space {id} left the machine that listed its alerts; list them again")
}

impl Coordination {
    /// Failures are logged, never returned: an alert of Shoal's must not fail
    /// the operation it describes.
    pub async fn notify(
        &self,
        daemon: &dyn Daemon,
        workspace: Option<&SpaceName>,
        kind: AlertKind,
        message: impl Into<String>,
    ) {
        self.notify_about(daemon, About::named(workspace), kind, message.into())
            .await;
    }

    /// Names repeat, so only its identity says which space the event is about.
    pub async fn notify_space(
        &self,
        daemon: &dyn Daemon,
        name: &SpaceName,
        id: &SpaceId,
        kind: AlertKind,
        message: impl Into<String>,
    ) {
        (self.notify_about(daemon, About::space(name, id), kind, message.into())).await;
    }

    /// A rename meanwhile cannot attribute the event to another workspace.
    pub async fn notify_about(
        &self,
        daemon: &dyn Daemon,
        about: About,
        kind: AlertKind,
        message: String,
    ) {
        self.notify_with_files(daemon, about, kind, message, &[])
            .await;
    }

    pub async fn notify_with_files(
        &self,
        daemon: &dyn Daemon,
        about: About,
        kind: AlertKind,
        message: String,
        files: &[SentFile],
    ) {
        let alert = NewAlert::shoal(kind, about, message).with_files(files);
        self.notifications
            .notify(daemon.coordinators(), alert)
            .await;
    }

    pub async fn record_notification(
        &self,
        daemon: &dyn Daemon,
        about: About,
        kind: AlertKind,
        message: impl Into<String>,
    ) -> Result<Sent> {
        (self.record_sent(daemon, NewAlert::shoal(kind, about, message.into()))).await
    }

    pub async fn record_sent(&self, daemon: &dyn Daemon, alert: NewAlert) -> Result<Sent> {
        self.notifications
            .record(daemon.coordinators(), alert)
            .await
    }

    pub async fn report_state_failure(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        error: &str,
    ) -> Result<()> {
        let space = daemon.spaces().space(selector).await?;
        let about = About::space(&space.name, &space.id);
        let error = error.replace(char::is_control, " ");
        let message = shoal_text::cut_bytes(
            format!("agent state report failed; {error}"),
            crate::validate::MAX_MESSAGE_LEN,
        );
        self.record_notification(daemon, about, AlertKind::StateReportFailed, message)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
