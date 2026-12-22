use anyhow::{Context as _, Result};
use shoal_ids::{delivery_ids::DeliveryId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::AlertKind,
    files::SentFile,
    hub::{
        link::{Call, Reply},
        routing::{Expired, HeldOutcome, Told, ToldAbout, ToldRecord},
    },
    space_names::SpaceName,
};

use super::membership;
use crate::{Hub, daemon::Daemon, daemon::Receiver};

use shoal_daemon_base::alerts::{About, NewAlert, Sender};

pub struct Event<'a> {
    pub name: &'a SpaceName,
    pub space: &'a SpaceId,
    pub kind: AlertKind,
    pub for_user: bool,
    pub message: String,
    pub files: &'a [SentFile],
    pub wakes: bool,
    pub delivery: DeliveryId,
}

impl Hub {
    /// An error leaves the event with the caller.
    pub async fn pass_up_now(
        &self,
        daemon: &dyn Daemon,
        above: SpaceId,
        event: Event<'_>,
    ) -> Result<()> {
        let told = told_above(above, event, &self.machine_name(daemon).await);
        if self.is_hub(daemon) {
            return (self
                .route_told(daemon, &self.own_member().await?, told)
                .await)
                .map(drop);
        }
        let calls = (self.member.calls()).context("this machine is not connected to the hub")?;
        calls.call(Call::Tell { told }).await.map(drop)
    }

    pub fn reaches_hub(&self, daemon: &dyn Daemon) -> bool {
        self.is_hub(daemon) || self.member.calls().is_some()
    }

    pub async fn message_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        kind: AlertKind,
        message: String,
    ) -> Result<()> {
        let told = Told {
            above: id.clone(),
            about: None,
            for_user: false,
            exact: false,
            past_acting: false,
            record: ToldRecord::Alert {
                kind,
                message,
                files: Vec::new(),
                wakes: kind.wakes(),
            },
            delivery: DeliveryId::generate(),
        };
        self.send_told(daemon, told).await
    }

    pub(super) async fn send_told(&self, daemon: &dyn Daemon, told: Told) -> Result<()> {
        if self.is_hub(daemon) {
            return (self
                .route_told(daemon, &self.own_member().await?, told)
                .await)
                .map(drop);
        }
        if membership::load(&self.store.state()).is_none() {
            anyhow::bail!("this machine joined no network to pass the event to");
        }
        self.call_or_hold(Call::Tell { told }).await.map(drop)
    }

    pub(super) async fn deliver_told(&self, daemon: &dyn Daemon, told: Told) -> Result<()> {
        match self.event_receiver(daemon, &told).await? {
            Receiver::Here(party) => self.deliver_here(daemon, told, party).await,
            Receiver::Elsewhere(onward) => {
                let told = Told {
                    above: onward.above,
                    past_acting: onward.past_acting,
                    ..told
                };
                self.send_told(daemon, told).await
            }
        }
    }

    pub(crate) async fn deliver_event(&self, daemon: &dyn Daemon, told: Told) -> Result<Reply> {
        match self.event_receiver(daemon, &told).await? {
            Receiver::Here(party) => {
                self.deliver_here(daemon, told, party).await?;
                Ok(Reply::Delivered)
            }
            Receiver::Elsewhere(next) => Ok(Reply::PassNoticeUp(next)),
        }
    }

    async fn event_receiver(&self, daemon: &dyn Daemon, told: &Told) -> Result<Receiver> {
        if told.exact {
            return Ok(Receiver::Here(told.above.clone()));
        }
        (daemon.spaces())
            .receiver_from(&told.above, told.past_acting)
            .await
    }

    async fn deliver_here(&self, daemon: &dyn Daemon, told: Told, party: SpaceId) -> Result<()> {
        if told.exact {
            return self.deliver_exact(daemon, told).await;
        }
        let (agent, user) = told.record.texts();
        // Space 0's alert is the user's, who reads a thread's post as its
        // notice rather than as the commands that answer it.
        let text = match party.is_root() {
            true => user,
            false => agent + self.workspace_note(daemon, &told.record, &party).await?,
        };
        let files = self.files_here(daemon, told.record.files()).await?;
        let alert = told_alert(&told, text, files);
        let took = (daemon.messages().alert(&party, alert, told.for_user)).await?;
        anyhow::ensure!(
            took || told.about.is_some(),
            "space {} has no agent to tell",
            told.above
        );
        Ok(())
    }

    async fn deliver_exact(&self, daemon: &dyn Daemon, told: Told) -> Result<()> {
        let (agent, _) = told.record.texts();
        let files = self.files_here(daemon, told.record.files()).await?;
        let alert = told_alert(&told, agent, files);
        (daemon.messages().alert(&told.above, alert, told.for_user))
            .await
            .map(drop)
    }

    /// The note `record` leaves the agent of the space `party` when that
    /// space is a workspace.
    async fn workspace_note<'r>(
        &self,
        daemon: &dyn Daemon,
        record: &'r ToldRecord,
        party: &SpaceId,
    ) -> Result<&'r str> {
        let note = record.workspace_note();
        if note.is_empty() {
            return Ok(note);
        }
        let space = daemon.spaces().find_space(party).await?;
        let workspace = space.is_some_and(|space| space.worktree().is_some());
        Ok(if workspace { note } else { "" })
    }

    /// Files this machine keeps itself go by their copy's path, as when an
    /// event it passed up comes back to it. Those whose
    /// record is gone are left out, as an alert of its own space shows them.
    async fn files_here(&self, daemon: &dyn Daemon, files: &[SentFile]) -> Result<Vec<SentFile>> {
        let machine = self.machine_name(daemon).await;
        let (back, elsewhere): (Vec<_>, Vec<_>) =
            (files.iter().cloned()).partition(|file| file.copy.is_on(&machine));
        if back.is_empty() {
            return Ok(elsewhere);
        }
        let mut here = daemon.files().kept_copies(back).await?;
        here.extend(elsewhere);
        Ok(here)
    }

    pub(super) async fn hear_expired(&self, daemon: &dyn Daemon, expired: Expired) {
        let (summary, machine) = (&expired.summary, &expired.machine);
        let queued = expired.queued_at.local_minutes();
        let message = match &expired.outcome {
            HeldOutcome::Expired => format!(
                "The hub dropped {summary}, which waited for machine {machine} from {queued} and expired before that machine connected"
            ),
            HeldOutcome::Unconfirmed => format!(
                "The hub delivered {summary}, which waited for machine {machine} from {queued}, but the link closed before {machine} confirmed it ran; check there before sending it again"
            ),
            HeldOutcome::Refused { reason } => format!(
                "Machine {machine} refused {summary}, which waited for it from {queued}: {reason}"
            ),
        };
        if let Some(space) = &expired.from
            && (daemon
                .messages()
                .message(space, AlertKind::HubExpired, message.clone())
                .await)
                .is_ok()
        {
            return;
        }
        self.notify(
            daemon,
            shoal_daemon_base::notifications::About::named(None),
            AlertKind::HubExpired,
            message.to_string(),
        )
        .await;
    }
}

/// The alert `told` makes, saying `message` with `files` this machine
/// keeps or names, which wakes its recipient as the sender said.
fn told_alert(told: &Told, message: String, files: Vec<SentFile>) -> NewAlert {
    let kind = told.record.kind();
    let about = (told.about.as_ref()).map_or_else(About::default, |about| {
        About::space(&about.name, &about.space)
    });
    let sender = match kind {
        AlertKind::Message if about.id.is_some() => Sender::Space,
        _ => Sender::Shoal,
    };
    let alert = NewAlert {
        sender,
        delivery: Some(told.delivery.clone()),
        ..NewAlert::shoal(kind, about, message).waking(told.record.wakes())
    };
    alert.with_files(&files)
}

fn told_above(above: SpaceId, event: Event<'_>, machine: &str) -> Told {
    let files = (event.files.iter())
        .map(|file| {
            let mut file = file.clone();
            file.copy.kept_on(machine);
            file
        })
        .collect();
    Told {
        above,
        about: Some(ToldAbout {
            space: event.space.clone(),
            name: event.name.clone(),
        }),
        for_user: event.for_user,
        exact: false,
        past_acting: false,
        record: ToldRecord::Alert {
            kind: event.kind,
            message: event.message,
            files,
            wakes: event.wakes,
        },
        delivery: event.delivery,
    }
}

#[cfg(test)]
pub(crate) mod tests;
