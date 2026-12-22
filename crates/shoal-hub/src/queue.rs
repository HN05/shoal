use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};
use std::{collections::HashSet, sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{
    Member,
    link::Call,
    notices::Notice,
    routing::{Expired, HeldOutcome, Onward, Queued},
};

use crate::members::record::HubMemberKind;
use crate::{
    Hub,
    daemon::Daemon,
    kept_messages::{self, Kept},
    log,
    time::UnixTime,
};

pub(crate) mod delivery;

pub(super) const LIFETIME: Duration = Duration::from_secs(7 * 24 * 60 * 60);

const SWEEP: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone)]
pub(super) struct Held {
    pub sender: MemberId,
    pub sender_space: Option<SpaceId>,
    pub call: Call,
    pub summary: String,
}

shoal_store::stored_record! {
    pub(crate) HeldKind(StoredHeld) kind hub_queue {
        const REFERENCES: &'static [Reference<StoredHeld>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |held| Some(Key::new(held.member_id.as_str())),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<StoredHeld>] = &[BY_MEMBER];

        fn key(held: &StoredHeld) -> Key {
            held_key(held.seq)
        }
    }
    schema = crate::SCHEMA;
    writer = HeldWriter;
    samples = tests::stored();
}

const BY_MEMBER: Index<StoredHeld> = Index {
    name: "by_member",
    key: |held| Some(Key::new(held.member_id.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredHeld {
    seq: i64,
    member_id: MemberId,
    call: Kept,
    sender: MemberId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sender_space: Option<SpaceId>,
    summary: String,
    queued_at: UnixTime,
    expires_at: UnixTime,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    delivering: bool,
}

/// Padded so that the
/// queue holds its calls in order.
fn held_key(seq: i64) -> Key {
    Key::new(format!("{seq:020}"))
}

struct Lapsed {
    machine: MemberId,
    held: Held,
    queued_at: UnixTime,
}

impl Hub {
    pub(super) async fn hold_for(&self, machine: &Member, held: Held) -> Result<Queued> {
        let now = UnixTime::now();
        let expires_at = now + LIFETIME;
        let to = machine.id.clone();
        (self.store)
            .write(move |tx| push(tx, &to, &held, now, expires_at))
            .await?;
        // Its link may have opened since the hub looked.
        self.wake_delivery(&machine.id);
        // An update for a dark machine's space may take it over.
        self.dark.look();
        Ok(Queued {
            machine: machine.id.clone(),
            name: machine.name.clone(),
            last_seen: machine.last_seen,
            expires_at,
        })
    }

    pub(super) fn wake_delivery(&self, member: &MemberId) {
        self.deliveries.of(member).notify_waiters();
    }

    pub(super) async fn expire_held(&self, daemon: &dyn Daemon) {
        let mut sweep = tokio::time::interval(SWEEP);
        loop {
            sweep.tick().await;
            if !self.is_hub(daemon) {
                continue;
            }
            if let Err(error) = self
                .slow_record
                .pass("hub expiry", self.drop_expired(daemon))
                .await
            {
                log!("hub: could not drop expired calls: {error:#}");
            }
        }
    }

    async fn drop_expired(&self, daemon: &dyn Daemon) -> Result<()> {
        let now = UnixTime::now();
        let lapsed = self.store.write(move |tx| take_expired(tx, now)).await?;
        if lapsed.is_empty() {
            return Ok(());
        }
        for lapsed in lapsed {
            self.tell_sender(daemon, lapsed, HeldOutcome::Expired).await;
        }
        Ok(())
    }
}

impl Hub {
    async fn tell_sender(&self, daemon: &dyn Daemon, lapsed: Lapsed, outcome: HeldOutcome) {
        let Lapsed {
            machine,
            held,
            queued_at,
        } = lapsed;
        if !reported(&held.call) {
            return;
        }
        let members = self
            .local_hub_overview(daemon)
            .await
            .map(|overview| overview.members);
        let name = (members.iter().flatten())
            .find(|member| member.id == machine)
            .map_or_else(|| machine.to_string(), |member| member.name.clone());
        let expired = Expired {
            from: held.sender_space,
            machine: name,
            summary: held.summary,
            queued_at,
            outcome,
        };
        if let Err(error) = self.send_expired(daemon, &held.sender, expired).await {
            log!("hub: could not tell a sender what became of its call: {error:#}");
        }
    }
}

/// A call that tells a sender what became of its call reports nothing
/// itself.
fn reported(call: &Call) -> bool {
    match call {
        Call::DeliverNotice { notice, .. } => matches!(notice, Notice::Event { .. }),
        Call::Expired { .. } => false,
        Call::Serve { request } => !request.unheard,
        _ => true,
    }
}

pub(super) fn push(
    tx: &Write<'_>,
    to: &MemberId,
    held: &Held,
    now: UnixTime,
    expires_at: UnixTime,
) -> Result<()> {
    let state = tx.state();
    let last = state.all::<HeldKind>().next_back().map(|held| held.seq);
    let stored = StoredHeld {
        seq: last.unwrap_or(0) + 1,
        member_id: to.clone(),
        call: kept_messages::keep(&held.call)?,
        sender: held.sender.clone(),
        sender_space: held.sender_space.clone(),
        summary: held.summary.clone(),
        queued_at: now,
        expires_at,
        delivering: false,
    };
    tx.put(&HeldWriter::new(), stored);
    Ok(())
}

fn claim_first(
    tx: &Write<'_>,
    member: &MemberId,
    now: UnixTime,
    waiting: &HashSet<SpaceId>,
) -> Result<Option<(i64, Lapsed)>> {
    for stored in held_by(&tx.state(), member) {
        if stored.delivering || stored.expires_at <= now {
            continue;
        }
        let seq = stored.seq;
        match decode(&stored) {
            Ok(lapsed) if waits_for_order(&lapsed.held.call, waiting) => continue,
            Ok(lapsed) => {
                let delivering = StoredHeld {
                    delivering: true,
                    ..stored
                };
                tx.put(&HeldWriter::new(), delivering);
                return Ok(Some((seq, lapsed)));
            }
            Err(error) => {
                log!("hub: dropped a held call: {error:#}");
                remove(tx, seq);
            }
        }
    }
    Ok(None)
}

fn held_by(state: &State, member: &MemberId) -> Vec<StoredHeld> {
    let mut held: Vec<StoredHeld> = (state
        .find::<HeldKind>(&BY_MEMBER, &Key::new(member.as_str())))
    .cloned()
    .collect();
    held.sort_by_key(|held| held.seq);
    held
}

pub(crate) fn waits_for_order(call: &Call, waiting: &HashSet<SpaceId>) -> bool {
    matches!(call, Call::DeliverNotice { notice: Notice::Threads { opener, .. }, .. } if waiting.contains(opener))
}

fn take_claimed(tx: &Write<'_>, member: &MemberId) -> Result<Vec<Lapsed>> {
    let claimed = held_by(&tx.state(), member)
        .into_iter()
        .filter(|held| held.delivering);
    let (retry, uncertain): (Vec<_>, Vec<_>) = claimed.partition(|held| {
        matches!(
            kept_messages::take::<Call>(&held.call),
            Ok(Call::DeliverNotice { .. })
        )
    });
    for held in retry {
        release(tx, held.seq);
    }
    Ok(readable(take(tx, uncertain.into_iter())))
}

fn take(tx: &Write<'_>, held: impl Iterator<Item = StoredHeld>) -> Vec<StoredHeld> {
    let taken: Vec<StoredHeld> = held.collect();
    for held in &taken {
        remove(tx, held.seq);
    }
    taken
}

fn release(tx: &Write<'_>, seq: i64) {
    let state = tx.state();
    if let Some(held) = state.get::<HeldKind>(&held_key(seq)) {
        let released = StoredHeld {
            delivering: false,
            ..held.clone()
        };
        tx.put(&HeldWriter::new(), released);
    }
}

fn decode(stored: &StoredHeld) -> Result<Lapsed> {
    let seq = stored.seq;
    let held = Held {
        sender: stored.sender.clone(),
        sender_space: stored.sender_space.clone(),
        call: kept_messages::take(&stored.call)
            .with_context(|| format!("the call held as {seq}"))?,
        summary: stored.summary.clone(),
    };
    Ok(Lapsed {
        machine: stored.member_id.clone(),
        held,
        queued_at: stored.queued_at,
    })
}

fn readable(held: Vec<StoredHeld>) -> Vec<Lapsed> {
    let decoded = held.iter().map(decode);
    let readable = decoded.filter_map(|decoded| {
        decoded
            .inspect_err(|error| log!("hub: dropped a held call: {error:#}"))
            .ok()
    });
    readable.collect()
}

pub(super) fn held_since(state: &State, member: &MemberId, since: UnixTime) -> Vec<Call> {
    let held = (held_by(state, member).into_iter()).map(|held| (held.call, held.queued_at));
    let calls = taken_since(held.collect(), since);
    (calls.iter())
        .filter_map(|call| kept_messages::take(call).ok())
        .collect()
}

fn taken_since<T>(held: Vec<(T, UnixTime)>, since: UnixTime) -> Vec<T> {
    (held.into_iter())
        .filter(|(_, queued_at)| *queued_at >= since)
        .map(|(call, _)| call)
        .collect()
}

fn continue_event(
    tx: &Write<'_>,
    seq: i64,
    own: &MemberId,
    next: Option<Onward>,
) -> Result<Option<MemberId>> {
    let state = tx.state();
    let Some(stored) = state.get::<HeldKind>(&held_key(seq)) else {
        return Ok(None);
    };
    let Call::DeliverNotice {
        id,
        notice: Notice::Event {
            mut told,
            mut fallback,
        },
    } = kept_messages::take(&stored.call)?
    else {
        anyhow::bail!("the held call is not an event");
    };
    let next = next.filter(|next| next.above != told.above).map(|next| {
        told.past_acting = next.past_acting;
        next.above
    });
    let Some(target) = crate::notices::routing::event_target(
        &state,
        own,
        &id.sender,
        &mut told,
        &mut fallback,
        next,
    ) else {
        remove(tx, seq);
        return Ok(None);
    };
    let call = Call::DeliverNotice {
        id,
        notice: Notice::Event { told, fallback },
    };
    tx.put(
        &HeldWriter::new(),
        StoredHeld {
            member_id: target.clone(),
            call: kept_messages::keep(&call)?,
            delivering: false,
            ..stored.clone()
        },
    );
    Ok(Some(target))
}

fn remove(tx: &Write<'_>, seq: i64) {
    tx.remove(&HeldWriter::new(), &held_key(seq));
}

fn take_expired(tx: &Write<'_>, now: UnixTime) -> Result<Vec<Lapsed>> {
    let state = tx.state();
    let expired = (state.all::<HeldKind>())
        .filter(|held| held.expires_at <= now && !held.delivering)
        .cloned();
    Ok(readable(take(tx, expired)))
}

pub(super) fn held_for(call: &Call) -> Option<&SpaceId> {
    match call {
        Call::Tell { told }
        | Call::DeliverNotice {
            notice: Notice::Event { told, .. },
            ..
        } => Some(&told.above),
        Call::Serve { request } => request.space.as_ref(),
        _ => None,
    }
}

pub(super) fn redirect(tx: &Write<'_>, id: &SpaceId, from: &MemberId, to: &MemberId) -> Result<()> {
    let unsent = (held_by(&tx.state(), from).into_iter()).filter(|held| !held.delivering);
    for held in held_for_space(unsent.collect(), id) {
        let moved = StoredHeld {
            member_id: to.clone(),
            ..held
        };
        tx.put(&HeldWriter::new(), moved);
    }
    Ok(())
}

fn held_for_space(held: Vec<StoredHeld>, id: &SpaceId) -> Vec<StoredHeld> {
    // A call this release no longer reads stays, for its delivery to drop.
    (held.into_iter())
        .filter(|held| {
            let call = kept_messages::take::<Call>(&held.call);
            call.is_ok_and(|call| held_for(&call) == Some(id))
        })
        .collect()
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn held_calls(state: &State) -> Vec<(MemberId, Call)> {
    let held = (state.all::<HeldKind>()).filter_map(|held| {
        let call = kept_messages::take(&held.call).ok()?;
        Some((held.member_id.clone(), call))
    });
    held.collect()
}

pub(super) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    take(tx, held_by(&tx.state(), member).into_iter());
    Ok(())
}

#[derive(Default)]
pub(super) struct Deliveries(
    std::sync::Mutex<std::collections::HashMap<MemberId, Arc<tokio::sync::Notify>>>,
);

impl Deliveries {
    fn of(&self, member: &MemberId) -> Arc<tokio::sync::Notify> {
        let mut deliveries = self.0.lock().unwrap();
        deliveries.entry(member.clone()).or_default().clone()
    }
}

#[cfg(test)]
mod tests;
