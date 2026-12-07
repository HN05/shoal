//! Events that go up a tree spanning machines.
use anyhow::{Context as _, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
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
use shoal_store::{Key, State, Write};

use super::{membership, session::Calls};
use crate::{
    Hub,
    daemon::Daemon,
    daemon::Receiver,
    kept_messages::{self, Kept},
    log,
};

shoal_store::stored_record! {
    /// A call this machine keeps for the hub while its link is down, kept as
    /// this release sent it.
    pub(crate) OutboxKind(Outgoing) kind hub_outbox {
        fn key(outgoing: &Outgoing) -> Key {
            outbox_key(outgoing.seq)
        }
    }
    schema = crate::SCHEMA;
    writer = OutboxWriter;
    samples = tests::outgoing();
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct Outgoing {
    /// Its place in the outbox, after every call it kept before.
    seq: i64,
    call: Kept,
}

/// The key of the call at `seq`, whose digits pad it so that the outbox
/// holds its calls in order.
fn outbox_key(seq: i64) -> Key {
    Key::new(format!("{seq:020}"))
}
use shoal_daemon_base::alerts::{About, NewAlert, Sender};

/// How often the outbox looks for what it keeps, besides when it keeps
/// something new.
const OUTBOX_LOOK: std::time::Duration = std::time::Duration::from_secs(60);

/// An event a space passes up: the space it is about, its alert kind, its
/// message and the records of the files it sent. It says too whether the
/// user receives it when no space above takes it, and the ID of its
/// delivery, which a sender that passes it up again keeps.
pub struct Event<'a> {
    pub name: &'a SpaceName,
    pub space: &'a SpaceId,
    pub kind: AlertKind,
    pub for_user: bool,
    pub message: String,
    /// What the agent that takes it reads, where that differs from
    /// `message`, which the user reads, as a thread's post does.
    pub agent: Option<String>,
    pub files: &'a [SentFile],
    pub delivery: DeliveryId,
}

impl Hub {
    /// Pass `event` up to the space `above`, which another machine runs.
    pub async fn pass_up(
        &self,
        daemon: &dyn Daemon,
        above: SpaceId,
        event: Event<'_>,
    ) -> Result<()> {
        let told = told_above(above, event, &self.machine_name(daemon).await);
        self.send_told(daemon, told).await
    }

    /// Pass `event` up to the space `above`, which another machine runs,
    /// only once the hub takes it, which holds it while that machine is
    /// offline: an error leaves it with the caller, as while this
    /// machine's link is down or the hub or that machine refused it.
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

    /// Whether this machine reaches the hub now: it is the hub, or its
    /// link to the hub is open.
    pub fn reaches_hub(&self, daemon: &dyn Daemon) -> bool {
        self.is_hub(daemon) || self.member.calls().is_some()
    }

    /// Message the agent of the space `id`, which another machine runs.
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
            record: ToldRecord::Alert {
                kind,
                message,
                files: Vec::new(),
            },
            delivery: DeliveryId::generate(),
        };
        self.send_told(daemon, told).await
    }

    /// Send `told` through the hub: this daemon's own routing on the hub,
    /// else this machine's link, or its outbox while the link is down.
    pub(super) async fn send_told(&self, daemon: &dyn Daemon, told: Told) -> Result<()> {
        if self.is_hub(daemon) {
            return (self
                .route_told(daemon, &self.own_member().await?, told)
                .await)
                .map(drop);
        }
        if self.store.read(|db| membership::load(db)).await?.is_none() {
            anyhow::bail!("this machine joined no hub to pass the event to");
        }
        self.call_or_hold(Call::Tell { told }).await.map(drop)
    }

    /// Make `call` over this machine's link, or keep it in the outbox,
    /// which sends it once the link opens, while the link is down or the
    /// call fails; the hub's reply, none for a call it kept.
    pub(crate) async fn call_or_hold(&self, call: Call) -> Result<Option<Reply>> {
        if let Some(calls) = self.member.calls()
            && let Ok(reply) = calls.call(call.clone()).await
        {
            return Ok(Some(reply));
        }
        (self.store).write(move |tx| push_outbox(tx, &call)).await?;
        // The link may have opened since this looked.
        self.outbox.notify_one();
        Ok(None)
    }

    /// Send what the outbox keeps over the link `calls` serves, as it comes,
    /// for as long as the link lasts.
    pub(super) async fn keep_sending_outbox(&self, calls: &Calls) -> std::convert::Infallible {
        loop {
            self.slow_record
                .pass("hub outbox", self.send_outbox(calls))
                .await;
            // A lost wake, at worst, waits for the next look.
            tokio::select! {
                () = self.outbox.notified() => {}
                () = tokio::time::sleep(OUTBOX_LOOK) => {}
            }
        }
    }

    /// Send what waited in the outbox for the link `calls` serves, oldest
    /// first, until none is left or a call fails, which keeps it for the
    /// next link.
    async fn send_outbox(&self, calls: &Calls) {
        loop {
            let next = match self.store.write(next_outbox).await {
                Ok(Some(next)) => next,
                Ok(None) => return,
                Err(error) => return log!("hub: could not read the outbox: {error:#}"),
            };
            let (seq, call) = next;
            match calls.call(call).await {
                Ok(_) => {}
                // The hub answered, but could not deliver it, as for a space
                // it no longer lists.
                Err(error) if self.member.calls().is_some() => {
                    log!("hub: an event in the outbox could not be passed up: {error:#}")
                }
                Err(_) => return,
            }
            let removed = self.store.write(move |tx| {
                remove_outbox(tx, seq);
                Ok(())
            });
            if let Err(error) = removed.await {
                return log!("hub: could not drop a sent event: {error:#}");
            }
        }
    }

    /// Deliver `told` to the nearest party from `told.above` up here, a
    /// space with an agent or else space 0, the user, which takes what is
    /// for the user. Otherwise pass it on to the machine where the tree
    /// goes on.
    pub(super) async fn deliver_told(&self, daemon: &dyn Daemon, told: Told) -> Result<()> {
        if told.exact {
            return self.deliver_exact(daemon, told).await;
        }
        let party = match daemon.spaces().receiver_from(&told.above).await? {
            Receiver::Here(party) => party,
            Receiver::Elsewhere(next) => {
                let told = Told {
                    above: next,
                    ..told
                };
                return self.send_told(daemon, told).await;
            }
        };
        let kind = told.record.kind();
        let (agent, user) = told.record.texts();
        // Space 0's alert is the user's, who reads a thread's post as its
        // notice rather than as the commands that answer it.
        let text = if party.is_root() { user } else { agent };
        let about = (told.about.as_ref()).map_or_else(About::default, |about| {
            About::space(&about.name, &about.space)
        });
        let files = self.files_here(daemon, told.record.files()).await?;
        let alert = told_alert(kind, about, text, files, told.delivery);
        let took = (daemon.messages().alert(&party, alert, told.for_user)).await?;
        anyhow::ensure!(
            took || told.about.is_some(),
            "space {} has no agent to tell",
            told.above
        );
        Ok(())
    }

    /// Queue `told` for the agent of `told.above` itself, a space of this
    /// machine, which reads it once it starts.
    async fn deliver_exact(&self, daemon: &dyn Daemon, told: Told) -> Result<()> {
        let kind = told.record.kind();
        let (agent, _) = told.record.texts();
        let about = (told.about.as_ref()).map_or_else(About::default, |about| {
            About::space(&about.name, &about.space)
        });
        let files = self.files_here(daemon, told.record.files()).await?;
        let alert = told_alert(kind, about, agent, files, told.delivery);
        (daemon.messages().alert(&told.above, alert, told.for_user))
            .await
            .map(drop)
    }

    /// `files` as this machine reads them. Those it keeps itself go by their
    /// copy's path, as when an event it passed up comes back to it. Those whose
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

    /// Tell whoever sent what expired at the hub: the space that sent it,
    /// when it still has an agent here, else the user.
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

/// The alert of `kind` with `message` about the space `about`, with its
/// `files`, that a told event of `delivery` becomes: that space's own
/// message, which it may withdraw, or else Shoal's alert about it.
fn told_alert(
    kind: AlertKind,
    about: About,
    message: String,
    files: Vec<SentFile>,
    delivery: DeliveryId,
) -> NewAlert {
    let sender = match kind {
        AlertKind::Message if about.id.is_some() => Sender::Space,
        _ => Sender::Shoal,
    };
    let alert = NewAlert {
        sender,
        delivery: Some(delivery),
        ..NewAlert::shoal(kind, about, message)
    };
    alert.with_files(&files)
}

/// What tells the space `above` of `event`, whose files `machine`, this
/// one, keeps.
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
        record: match event.agent {
            Some(agent) => ToldRecord::Thread {
                kind: event.kind,
                agent,
                user: event.message,
                files,
            },
            None => ToldRecord::Alert {
                kind: event.kind,
                message: event.message,
                files,
            },
        },
        delivery: event.delivery,
    }
}

fn push_outbox(tx: &Write<'_>, call: &Call) -> Result<()> {
    let state = tx.state();
    let last = state.all::<OutboxKind>().map(|kept| kept.seq).last();
    let outgoing = Outgoing {
        seq: last.unwrap_or(0) + 1,
        call: kept_messages::keep(call)?,
    };
    tx.put(&OutboxWriter::new(), outgoing);
    Ok(())
}

/// The first call in the outbox that this release reads, with its place,
/// dropping and logging those before it that another release kept.
pub(super) fn next_outbox(tx: &Write<'_>) -> Result<Option<(i64, Call)>> {
    while let Some((seq, call)) = first_outbox(&tx.state()) {
        match call {
            Ok(call) => return Ok(Some((seq, call))),
            Err(error) => {
                log!("hub: dropped an event from the outbox: {error:#}");
                remove_outbox(tx, seq);
            }
        }
    }
    Ok(None)
}

/// The first call in the outbox, with its place, or why this release no
/// longer takes it.
pub(super) fn first_outbox(state: &State) -> Option<(i64, Result<Call>)> {
    let first = state.all::<OutboxKind>().next()?;
    Some((first.seq, kept_messages::take(&first.call)))
}

fn remove_outbox(tx: &Write<'_>, seq: i64) {
    tx.remove(&OutboxWriter::new(), &outbox_key(seq));
}

#[cfg(test)]
mod tests;
