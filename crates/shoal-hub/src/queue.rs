use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};
use std::collections::{BTreeSet, HashSet};
use std::{sync::Arc, time::Duration};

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
mod following;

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
            |held| held.to.machine().map(|machine| Key::new(machine.as_str())),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<StoredHeld>] = &[BY_MEMBER, BY_SPACE];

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
    key: |held| held.to.machine().map(|machine| Key::new(machine.as_str())),
};

const BY_SPACE: Index<StoredHeld> = Index {
    name: "by_space",
    key: |held| match &held.to {
        Bound::Space { space, .. } => Some(Key::new(space.as_str())),
        Bound::Machine(_) | Bound::Delivering(_) => None,
    },
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredHeld {
    seq: i64,
    to: Bound,
    call: Kept,
    sender: MemberId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sender_space: Option<SpaceId>,
    summary: String,
    queued_at: UnixTime,
    expires_at: UnixTime,
}

/// Where a held call goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Bound {
    /// A call that names no space waits for its machine.
    Machine(MemberId),
    /// A call that names a space goes to the machine that has the space
    /// when it goes, however the space got there. Once the space has
    /// ended, it goes to the machine it was last sent to, which passes it
    /// on or refuses it.
    Space { space: SpaceId, sent_to: MemberId },
    /// Claimed for delivery to this machine.
    Delivering(MemberId),
}

impl Bound {
    /// The call goes to `machine` only when it names no space.
    fn of(call: &Call, machine: &MemberId) -> Self {
        match held_for(call) {
            Some(space) if !space.is_root() => Self::Space {
                space: space.clone(),
                sent_to: machine.clone(),
            },
            _ => Self::Machine(machine.clone()),
        }
    }

    fn machine(&self) -> Option<&MemberId> {
        match self {
            Self::Machine(machine) | Self::Delivering(machine) => Some(machine),
            Self::Space { .. } => None,
        }
    }

    fn delivering(&self) -> bool {
        matches!(self, Self::Delivering(_))
    }
}

/// Padded so that the
/// queue holds its calls in order.
fn held_key(seq: i64) -> Key {
    Key::new(format!("{seq:020}"))
}

struct Lapsed {
    waited_for: WaitedFor,
    held: Held,
    queued_at: UnixTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum WaitedFor {
    Machine(MemberId),
    /// A space no machine had as the call lapsed.
    Space(SpaceId),
}

impl Hub {
    pub(super) async fn hold_for(&self, machine: &Member, held: Held) -> Result<Queued> {
        let now = UnixTime::now();
        let expires_at = now + LIFETIME;
        let to = machine.id.clone();
        let waits_for = (self.store)
            .write(move |tx| push(tx, &to, &held, now, expires_at))
            .await?;
        // Its link may have opened since the hub looked, or its space
        // moved to a machine that is connected.
        if let Some(waits_for) = &waits_for {
            self.wake_delivery(waits_for);
        }
        // An update for a dark machine's space may take it over.
        self.dark.look();
        let waits_on = self.waits_on(machine, waits_for).await;
        Ok(Queued {
            machine: waits_on.id,
            name: waits_on.name,
            last_seen: waits_on.last_seen,
            expires_at,
        })
    }

    /// The machine a call sent to `sent_to` waits for: another one where
    /// its space went, or `sent_to` while the space waits for a machine.
    async fn waits_on(&self, sent_to: &Member, waits_for: Option<MemberId>) -> Member {
        match waits_for {
            Some(other) if other != sent_to.id => {
                (self.hub_machine(&other).await).unwrap_or_else(|_| sent_to.clone())
            }
            _ => sent_to.clone(),
        }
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
            waited_for,
            held,
            queued_at,
        } = lapsed;
        if !reported(&held.call) {
            return;
        }
        let name = match waited_for {
            WaitedFor::Machine(machine) => self.member_name(&machine).await,
            WaitedFor::Space(space) => format!("of space {}", self.shown_space(&space).await),
        };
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

/// Hold `held` for `machine`, or for the machine of the space it names,
/// and return the machine it waits for now.
pub(super) fn push(
    tx: &Write<'_>,
    machine: &MemberId,
    held: &Held,
    now: UnixTime,
    expires_at: UnixTime,
) -> Result<Option<MemberId>> {
    let state = tx.state();
    let last = state.all::<HeldKind>().next_back().map(|held| held.seq);
    let to = Bound::of(&held.call, machine);
    let waits_for = following::waits_for(&state, &to)?;
    let stored = StoredHeld {
        seq: last.unwrap_or(0) + 1,
        to,
        call: kept_messages::keep(&held.call)?,
        sender: held.sender.clone(),
        sender_space: held.sender_space.clone(),
        summary: held.summary.clone(),
        queued_at: now,
        expires_at,
    };
    tx.put(&HeldWriter::new(), stored);
    Ok(waits_for)
}

fn claim_first(
    tx: &Write<'_>,
    member: &MemberId,
    now: UnixTime,
    waiting: &HashSet<SpaceId>,
) -> Result<Option<(i64, Lapsed)>> {
    for stored in held_by(&tx.state(), member)? {
        if stored.to.delivering() || stored.expires_at <= now {
            continue;
        }
        let seq = stored.seq;
        match decode(&stored, WaitedFor::Machine(member.clone())) {
            Ok(lapsed) if waits_for_order(&lapsed.held.call, waiting) => continue,
            Ok(lapsed) => {
                let delivering = StoredHeld {
                    to: Bound::Delivering(member.clone()),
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

/// What waits for `member` or goes to it now, oldest first: what it was
/// held for and what is held for the spaces it has.
fn held_by(state: &State, member: &MemberId) -> Result<Vec<StoredHeld>> {
    let mut held: Vec<StoredHeld> = (state
        .find::<HeldKind>(&BY_MEMBER, &Key::new(member.as_str())))
    .cloned()
    .collect();
    held.extend(following::held_for_spaces_of(state, member)?);
    held.sort_by_key(|held| held.seq);
    Ok(held)
}

pub(crate) fn waits_for_order(call: &Call, waiting: &HashSet<SpaceId>) -> bool {
    matches!(call, Call::DeliverNotice { notice: Notice::Threads { opener, .. }, .. } if waiting.contains(opener))
}

/// What a pass over `member` found claimed for it from an earlier pass.
struct Unfinished {
    /// Sent without a reply, so the hub cannot tell whether they arrived.
    uncertain: Vec<Lapsed>,
    /// The machines the calls it may send again wait for now.
    released_to: BTreeSet<MemberId>,
}

fn take_claimed(tx: &Write<'_>, member: &MemberId) -> Result<Unfinished> {
    let claimed = (held_by(&tx.state(), member)?.into_iter())
        .filter(|held| held.to == Bound::Delivering(member.clone()));
    let (retry, uncertain): (Vec<_>, Vec<_>) = claimed.partition(|held| {
        matches!(
            kept_messages::take::<Call>(&held.call),
            Ok(Call::DeliverNotice { .. })
        )
    });
    let mut released_to = BTreeSet::new();
    for held in retry {
        released_to.extend(release(tx, held.seq)?);
    }
    let taken = take(tx, uncertain.into_iter());
    let lapsed = taken
        .into_iter()
        .map(|held| (held, WaitedFor::Machine(member.clone())));
    Ok(Unfinished {
        uncertain: readable(lapsed),
        released_to,
    })
}

fn take(tx: &Write<'_>, held: impl Iterator<Item = StoredHeld>) -> Vec<StoredHeld> {
    let taken: Vec<StoredHeld> = held.collect();
    for held in &taken {
        remove(tx, held.seq);
    }
    taken
}

/// A call that names a space follows it again once released, and one this
/// release no longer reads stays with the machine, for its delivery to
/// drop. Returns the machine it waits for now.
fn release(tx: &Write<'_>, seq: i64) -> Result<Option<MemberId>> {
    let state = tx.state();
    let Some(held) = state.get::<HeldKind>(&held_key(seq)) else {
        return Ok(None);
    };
    let Bound::Delivering(machine) = &held.to else {
        return Ok(None);
    };
    let to = match kept_messages::take::<Call>(&held.call) {
        Ok(call) => Bound::of(&call, machine),
        Err(_) => Bound::Machine(machine.clone()),
    };
    let waits_for = following::waits_for(&state, &to)?;
    let released = StoredHeld { to, ..held.clone() };
    tx.put(&HeldWriter::new(), released);
    Ok(waits_for)
}

fn decode(stored: &StoredHeld, waited_for: WaitedFor) -> Result<Lapsed> {
    let seq = stored.seq;
    let held = Held {
        sender: stored.sender.clone(),
        sender_space: stored.sender_space.clone(),
        call: kept_messages::take(&stored.call)
            .with_context(|| format!("the call held as {seq}"))?,
        summary: stored.summary.clone(),
    };
    Ok(Lapsed {
        waited_for,
        held,
        queued_at: stored.queued_at,
    })
}

fn readable(held: impl Iterator<Item = (StoredHeld, WaitedFor)>) -> Vec<Lapsed> {
    let decoded = held.map(|(held, waited_for)| decode(&held, waited_for));
    let readable = decoded.filter_map(|decoded| {
        decoded
            .inspect_err(|error| log!("hub: dropped a held call: {error:#}"))
            .ok()
    });
    readable.collect()
}

pub(super) fn held_since(state: &State, member: &MemberId, since: UnixTime) -> Result<Vec<Call>> {
    let held = (held_by(state, member)?.into_iter()).map(|held| (held.call, held.queued_at));
    let calls = taken_since(held.collect(), since);
    Ok((calls.iter())
        .filter_map(|call| kept_messages::take(call).ok())
        .collect())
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
    let to = Bound::of(&call, &target);
    let waits_for = following::waits_for(&state, &to)?;
    tx.put(
        &HeldWriter::new(),
        StoredHeld {
            to,
            call: kept_messages::keep(&call)?,
            ..stored.clone()
        },
    );
    Ok(waits_for)
}

fn remove(tx: &Write<'_>, seq: i64) {
    tx.remove(&HeldWriter::new(), &held_key(seq));
}

fn take_expired(tx: &Write<'_>, now: UnixTime) -> Result<Vec<Lapsed>> {
    let state = tx.state();
    let expired = (state.all::<HeldKind>())
        .filter(|held| held.expires_at <= now && !held.to.delivering())
        .cloned();
    let mut lapsed = Vec::new();
    for held in take(tx, expired) {
        let waited_for = waited_for(&state, &held.to)?;
        lapsed.push((held, waited_for));
    }
    Ok(readable(lapsed.into_iter()))
}

fn waited_for(state: &State, to: &Bound) -> Result<WaitedFor> {
    Ok(match (following::waits_for(state, to)?, to) {
        (Some(machine), _) => WaitedFor::Machine(machine),
        (None, Bound::Space { space, .. }) => WaitedFor::Space(space.clone()),
        (None, Bound::Machine(machine) | Bound::Delivering(machine)) => {
            WaitedFor::Machine(machine.clone())
        }
    })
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

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn held_calls(state: &State) -> Vec<(MemberId, Call)> {
    let held = (state.all::<HeldKind>()).filter_map(|held| {
        let call = kept_messages::take(&held.call).ok()?;
        let machine = following::waits_for(state, &held.to).ok()??;
        Some((machine, call))
    });
    held.collect()
}

/// What is held for the spaces `member` had follows them, or lapses.
pub(super) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    let state = tx.state();
    let held = state.find::<HeldKind>(&BY_MEMBER, &Key::new(member.as_str()));
    take(tx, held.cloned());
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
