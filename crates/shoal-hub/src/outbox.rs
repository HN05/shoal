use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::hub::link::{Call, Reply};
use shoal_store::{Key, State, Write};

use shoal_daemon_base::signals::Wake;
use shoal_protocol::hub::notices::{Notice, NoticeId};

use crate::{
    Hub,
    daemon::Daemon,
    kept_messages::{self, Kept},
    log, membership,
    session::{Unanswered, Unsent},
};

const OUTBOX_LOOK: std::time::Duration = std::time::Duration::from_secs(60);

shoal_store::stored_record! {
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
    seq: i64,
    call: Kept,
}

fn outbox_key(seq: i64) -> Key {
    Key::new(format!("{seq:020}"))
}

impl Hub {
    pub(crate) async fn call_or_hold(&self, call: Call) -> Result<Option<Reply>> {
        if let Some(calls) = self.member.calls()
            && let Ok(reply) = calls.call(call.clone()).await
        {
            return Ok(Some(reply));
        }
        (self.store).write(move |tx| push_outbox(tx, &call)).await?;
        // The link may have opened since this looked.
        self.wake_outbox();
        Ok(None)
    }

    pub(crate) fn wake_outbox(&self) {
        self.signals.wake(Wake::HubOutbox.into());
    }

    pub(super) async fn keep_sending_outbox(
        &self,
        daemon: &dyn Daemon,
    ) -> std::convert::Infallible {
        loop {
            self.slow_record
                .pass("hub outbox", self.send_outbox(daemon))
                .await;
            // A lost wake, at worst, waits for the next look.
            tokio::select! {
                () = self.signals.hub_outbox_woken() => {}
                () = tokio::time::sleep(OUTBOX_LOOK) => {}
            }
        }
    }

    pub(crate) async fn send_outbox(&self, daemon: &dyn Daemon) {
        loop {
            let hub = self.is_hub(daemon);
            let (seq, call) = match self.store.write(move |tx| next_outbox(tx, hub)).await {
                Ok(Some(next)) => next,
                Ok(None) => return,
                Err(error) => return log!("hub: could not read the outbox: {error:#}"),
            };
            if !self.handed_off(daemon, call).await {
                return;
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

    async fn handed_off(&self, daemon: &dyn Daemon, call: Call) -> bool {
        let calls = match call {
            Call::SubmitNotice {
                member: Some(ref sender),
                ..
            } => {
                let joined = membership::load(&self.store.state());
                if joined.is_none_or(|j| j.revoked || j.membership.member != *sender) {
                    return true;
                }
                self.member.calls_as(sender)
            }
            Call::SubmitNotice {
                member: None,
                number: Some(number),
                notice,
            } => {
                if !self.is_hub(daemon) {
                    return false;
                }
                return match self.submit_here(number, notice).await {
                    Ok(_) => true,
                    Err(error) => {
                        log!("hub: could not queue its own notice: {error:#}");
                        false
                    }
                };
            }
            _ => self.member.calls(),
        };
        let Some(calls) = calls else {
            return false;
        };
        let notice = matches!(call, Call::SubmitNotice { .. });
        match calls.call(call).await {
            Ok(Reply::Delivered) => true,
            Ok(_) => !notice,
            Err(error) if error.is::<Unsent>() || error.is::<Unanswered>() => false,
            Err(error) => {
                log!("hub: refused an event in the outbox: {error:#}");
                true
            }
        }
    }

    async fn submit_here(&self, number: u64, notice: Notice) -> Result<Reply> {
        let sender = self.own_member().await?;
        self.accept_notice(NoticeId { sender, number }, notice)
            .await
    }
}

pub(crate) fn push_outbox(tx: &Write<'_>, call: &Call) -> Result<()> {
    let state = tx.state();
    let last = state.all::<OutboxKind>().next_back().map(|kept| kept.seq);
    let outgoing = Outgoing {
        seq: last.unwrap_or(0) + 1,
        call: kept_messages::keep(call)?,
    };
    tx.put(&OutboxWriter::new(), outgoing);
    Ok(())
}

pub(super) fn next_outbox(tx: &Write<'_>, hub: bool) -> Result<Option<(i64, Call)>> {
    while let Some((seq, call)) = first_outbox(&tx.state(), hub) {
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

pub(super) fn first_outbox(state: &State, hub: bool) -> Option<(i64, Result<Call>)> {
    state.all::<OutboxKind>().find_map(|row| {
        let call = kept_messages::take::<Call>(&row.call);
        if matches!(&call, Ok(Call::SubmitNotice { member: Some(sender), number: None, .. })
            if membership::load(state).is_some_and(|j| !j.revoked && j.membership.member == *sender)) {
            return None;
        }
        let local = matches!(call, Ok(Call::SubmitNotice { member: None, .. }));
        (call.is_err() || local == hub).then_some((row.seq, call))
    })
}

fn remove_outbox(tx: &Write<'_>, seq: i64) {
    tx.remove(&OutboxWriter::new(), &outbox_key(seq));
}

mod deferred;
pub(super) use deferred::{confirm, defer, deferred_ids, reconcile_deferred};

#[cfg(test)]
mod tests;
