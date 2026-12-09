//! What the hub holds for a joined machine while it is offline, delivered
//! in order once it connects.
use shoal_daemon_base::claims::ClaimKind;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};
use std::{sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{
    Member,
    link::{Call, Reply},
    routing::{Expired, HeldOutcome, Queued},
};
use shoal_protocol::protocol::{Body, Response};

use super::session::{Calls, Unanswered, Unsent};
use crate::members::record::HubMemberKind;
use crate::{
    Hub,
    daemon::Daemon,
    kept_messages::{self, Kept},
    log,
    time::UnixTime,
};

/// How long the hub holds a request or event for an offline machine.
pub(super) const LIFETIME: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How often the hub drops what expired.
const SWEEP: Duration = Duration::from_secs(10 * 60);

/// A call the hub holds for an offline machine, with who sent it and what
/// it is, which the sender hears of should it expire.
#[derive(Debug, Clone)]
pub(super) struct Held {
    pub sender: MemberId,
    pub sender_space: Option<SpaceId>,
    pub call: Call,
    pub summary: String,
}

shoal_store::stored_record! {
    /// A call the hub holds for an offline machine, kept as its sender's
    /// release sent it, with who sent it, what it is and when it expires.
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

/// The calls held for each machine.
const BY_MEMBER: Index<StoredHeld> = Index {
    name: "by_member",
    key: |held| Some(Key::new(held.member_id.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredHeld {
    /// Its place in the queue, after every call held before.
    seq: i64,
    /// The machine it is held for.
    member_id: MemberId,
    call: Kept,
    sender: MemberId,
    /// The space that sent it, none for its machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sender_space: Option<SpaceId>,
    summary: String,
    queued_at: UnixTime,
    expires_at: UnixTime,
    /// Whether the hub sent it and waits to hear back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    delivering: bool,
}

/// The key of the call held at `seq`, whose digits pad it so that the
/// queue holds its calls in order.
fn held_key(seq: i64) -> Key {
    Key::new(format!("{seq:020}"))
}

/// A held call that expired, or that the hub delivered, with the machine
/// it was for.
struct Lapsed {
    machine: MemberId,
    held: Held,
    queued_at: UnixTime,
}

impl Hub {
    /// Hold `held` for the offline machine `machine` until it connects.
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

    /// Deliver what the hub holds for `member` now, should its link be open.
    pub(super) fn wake_delivery(&self, member: &MemberId) {
        self.deliveries.of(member).notify_one();
    }

    /// Deliver what the hub holds for `member` over its link `link`, as it
    /// comes, until another link replaces it or it closes.
    pub(super) async fn keep_delivering(
        self: Arc<Self>,
        daemon: Arc<dyn Daemon>,
        member: MemberId,
        link: Arc<Calls>,
    ) {
        let wake = self.deliveries.of(&member);
        loop {
            let to = Recipient::Link(&member);
            self.deliver_held(&*daemon, to).await;
            // What the hub holds meanwhile wakes it; a lost wake, at worst,
            // waits for the next look.
            tokio::select! {
                () = wake.notified() => {}
                () = tokio::time::sleep(SWEEP) => {}
            }
            let open = self.links.calls(&member);
            if !open.is_some_and(|calls| Arc::ptr_eq(&calls, &link)) {
                return;
            }
        }
    }

    /// Deliver what the hub holds for its own machine, as for a space taken
    /// over to it, answering each call here.
    pub(super) async fn deliver_held_here(&self, daemon: &dyn Daemon) {
        match self.own_member().await {
            Ok(own) => self.deliver_held(daemon, Recipient::Here(&own)).await,
            Err(error) => log!("hub: could not deliver what it held here: {error:#}"),
        }
    }

    /// Deliver what the hub holds for `recipient`, oldest first, until none is
    /// left or its link closes. A call that never left stays for the next link.
    /// A call the machine received but never answered is not sent again, since
    /// it may have run. Its sender hears that it went unconfirmed.
    async fn deliver_held(&self, daemon: &dyn Daemon, recipient: Recipient<'_>) {
        let member = recipient.member();
        let _delivering = match self.claim(ClaimKind::HubDelivery, member.as_str()).await {
            Ok(claim) => claim,
            Err(error) => return log!("hub: could not claim the delivery to {member}: {error:#}"),
        };
        if let Err(error) = self.drop_expired(daemon).await {
            return log!("hub: could not drop expired calls: {error:#}");
        }
        // Sent before the hub stopped, without its machine's answer.
        let to = member.clone();
        match self.store.write(move |tx| take_claimed(tx, &to)).await {
            Ok(uncertain) => {
                for lapsed in uncertain {
                    self.tell_sender(daemon, lapsed, HeldOutcome::Unconfirmed)
                        .await;
                }
            }
            Err(error) => return log!("hub: could not read what it held: {error:#}"),
        }
        loop {
            let (to, now) = (member.clone(), UnixTime::now());
            let next = match self.store.write(move |tx| claim_first(tx, &to, now)).await {
                Ok(Some(next)) => next,
                Ok(None) => return,
                Err(error) => return log!("hub: could not read what it holds: {error:#}"),
            };
            let (seq, lapsed) = next;
            let call = lapsed.held.call.clone();
            let sent = match recipient {
                Recipient::Here(_) => self.answer_hub_call(daemon, call).await,
                Recipient::Link(member) => match self.links.calls(member) {
                    Some(calls) => calls.call(call).await,
                    None => return self.release_claim(seq).await,
                },
            };
            let outcome = match sent {
                Ok(reply) => refusal(&reply).map(|reason| HeldOutcome::Refused { reason }),
                Err(error) if error.is::<Unsent>() => return self.release_claim(seq).await,
                Err(error) if error.is::<Unanswered>() => Some(HeldOutcome::Unconfirmed),
                Err(error) => Some(HeldOutcome::Refused {
                    reason: format!("{error:#}"),
                }),
            };
            if let Some(outcome) = outcome {
                self.tell_sender(daemon, lapsed, outcome).await;
            }
            let removed = self.store.write(move |tx| {
                remove(tx, seq);
                Ok(())
            });
            if let Err(error) = removed.await {
                return log!("hub: could not drop a delivered call: {error:#}");
            }
        }
    }

    /// Let the held call `seq`, which never left, go with the next link.
    async fn release_claim(&self, seq: i64) {
        let released = self.store.write(move |tx| {
            release(tx, seq);
            Ok(())
        });
        let released = released.await;
        if let Err(error) = released {
            log!("hub: could not keep a held call for the next link: {error:#}");
        }
    }

    /// Drop what the hub held past its lifetime, every [`SWEEP`] while this
    /// daemon is the hub, telling each sender what expired.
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

/// The machine the hub delivers what it holds to: one over its link, or
/// the hub's own, which answers here.
#[derive(Clone, Copy)]
enum Recipient<'a> {
    Link(&'a MemberId),
    Here(&'a MemberId),
}

impl<'a> Recipient<'a> {
    fn member(self) -> &'a MemberId {
        match self {
            Self::Link(member) | Self::Here(member) => member,
        }
    }
}

/// Why the machine refused what `reply` answers, a forwarded request whose
/// response is an error.
fn refusal(reply: &Reply) -> Option<String> {
    let Reply::Answered(answered) = reply else {
        return None;
    };
    let mut responses = (answered.frames.iter())
        .filter_map(|frame| serde_json::from_value::<Response>(frame.clone()).ok());
    responses.find_map(|response| match response.body {
        Body::Error { message, .. } => Some(message),
        _ => None,
    })
}

impl Hub {
    /// Tell the sender of `lapsed` its `outcome`, where it hears of it.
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

/// Whether the sender of `call` hears what became of it once the hub held
/// it: not of what tells a sender of one, nor of a request it does not
/// hear of.
fn reported(call: &Call) -> bool {
    match call {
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

/// Claim the oldest call held for `member` that the hub has not sent and
/// that has not expired by `now`, with its place in the queue.
fn claim_first(tx: &Write<'_>, member: &MemberId, now: UnixTime) -> Result<Option<(i64, Lapsed)>> {
    while let Some(stored) = oldest_unsent(&tx.state(), member, now) {
        let seq = stored.seq;
        match decode(&stored) {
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

/// The calls held for `member`, oldest first.
fn held_by(state: &State, member: &MemberId) -> Vec<StoredHeld> {
    let mut held: Vec<StoredHeld> = (state
        .find::<HeldKind>(&BY_MEMBER, &Key::new(member.as_str())))
    .cloned()
    .collect();
    held.sort_by_key(|held| held.seq);
    held
}

/// The oldest call held for `member` that the hub has not sent and that
/// has not expired by `now`.
fn oldest_unsent(state: &State, member: &MemberId, now: UnixTime) -> Option<StoredHeld> {
    (held_by(state, member).into_iter()).find(|held| !held.delivering && held.expires_at > now)
}

/// Take the calls held for `member` that the hub sent without hearing
/// back, oldest first, as when it stopped meanwhile.
fn take_claimed(tx: &Write<'_>, member: &MemberId) -> Result<Vec<Lapsed>> {
    let claimed = (held_by(&tx.state(), member).into_iter()).filter(|held| held.delivering);
    Ok(readable(take(tx, claimed)))
}

/// Remove `held` from the queue, returning it.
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

/// The held call `stored` holds.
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

/// The held calls `held` holds, leaving out and logging those this release
/// no longer reads.
fn readable(held: Vec<StoredHeld>) -> Vec<Lapsed> {
    let decoded = held.iter().map(decode);
    let readable = decoded.filter_map(|decoded| {
        decoded
            .inspect_err(|error| log!("hub: dropped a held call: {error:#}"))
            .ok()
    });
    readable.collect()
}

/// The calls the hub holds for `member` that it took since `since`, but
/// those this release no longer reads.
pub(super) fn held_since(state: &State, member: &MemberId, since: UnixTime) -> Vec<Call> {
    let held = (held_by(state, member).into_iter()).map(|held| (held.call, held.queued_at));
    let calls = taken_since(held.collect(), since);
    (calls.iter())
        .filter_map(|call| kept_messages::take(call).ok())
        .collect()
}

/// The calls of `held` the hub took since `since`, in their order.
fn taken_since<T>(held: Vec<(T, UnixTime)>, since: UnixTime) -> Vec<T> {
    (held.into_iter())
        .filter(|(_, queued_at)| *queued_at >= since)
        .map(|(call, _)| call)
        .collect()
}

fn remove(tx: &Write<'_>, seq: i64) {
    tx.remove(&HeldWriter::new(), &held_key(seq));
}

/// Take the calls held past `now` that the hub is not sending, oldest
/// first.
fn take_expired(tx: &Write<'_>, now: UnixTime) -> Result<Vec<Lapsed>> {
    let state = tx.state();
    let expired = (state.all::<HeldKind>())
        .filter(|held| held.expires_at <= now && !held.delivering)
        .cloned();
    Ok(readable(take(tx, expired)))
}

/// The space the held `call` is for, an event's or a request's, none for
/// one for its machine.
pub(super) fn held_for(call: &Call) -> Option<&SpaceId> {
    match call {
        Call::Tell { told } => Some(&told.above),
        Call::Serve { request } => request.space.as_ref(),
        _ => None,
    }
}

/// Hold for `to` the events and requests the hub holds for the space `id`
/// on `from`, which `to` took over, but one it is sending now.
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

/// The calls of `held` held for the space `id`.
fn held_for_space(held: Vec<StoredHeld>, id: &SpaceId) -> Vec<StoredHeld> {
    // A call this release no longer reads stays, for its delivery to drop.
    (held.into_iter())
        .filter(|held| {
            let call = kept_messages::take::<Call>(&held.call);
            call.is_ok_and(|call| held_for(&call) == Some(id))
        })
        .collect()
}

/// Each call the hub holds, oldest first, with the machine it holds it
/// for, but those this release no longer reads.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn held_calls(state: &State) -> Vec<(MemberId, Call)> {
    let held = (state.all::<HeldKind>()).filter_map(|held| {
        let call = kept_messages::take(&held.call).ok()?;
        Some((held.member_id.clone(), call))
    });
    held.collect()
}

/// Drop what the hub holds for `member`, which it revoked.
pub(super) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    take(tx, held_by(&tx.state(), member).into_iter());
    Ok(())
}

/// What wakes the delivery to each machine when the hub holds something
/// new for it.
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
