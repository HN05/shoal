use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::hub::link::{Call, Reply};
use shoal_store::{Key, State, Write};
use shoal_daemon_base::signals::Wake;

use crate::{
    Hub,
    kept_messages::{self, Kept},
    log,
    session::Calls,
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

    pub(super) async fn keep_sending_outbox(&self, calls: &Calls) -> std::convert::Infallible {
        loop {
            self.slow_record
                .pass("hub outbox", self.send_outbox(calls))
                .await;
            // A lost wake, at worst, waits for the next look.
            tokio::select! {
                () = self.signals.hub_outbox_woken() => {}
                () = tokio::time::sleep(OUTBOX_LOOK) => {}
            }
        }
    }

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

pub(super) fn first_outbox(state: &State) -> Option<(i64, Result<Call>)> {
    let first = state.all::<OutboxKind>().next()?;
    Some((first.seq, kept_messages::take(&first.call)))
}

fn remove_outbox(tx: &Write<'_>, seq: i64) {
    tx.remove(&OutboxWriter::new(), &outbox_key(seq));
}

#[cfg(test)]
mod tests;
