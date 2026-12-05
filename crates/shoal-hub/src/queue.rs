//! What the hub holds for a joined machine while it is offline, delivered
//! in order once it connects.
use rusqlite::Connection;
use shoal_daemon_base::claims::ClaimKind;
use shoal_store::Write;
use shoal_store::records::Json;
use std::{sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use rusqlite::{OptionalExtension as _, params};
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
use crate::{
    Hub,
    daemon::Daemon,
    kept_messages::{self, KeptMessage},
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
    /// Who sent a call the hub holds, what it is, and when the hub took it.
    HeldRecord(StoredHeld) in hub_queue.record;
    schema = crate::SCHEMA;
    samples = vec![
        StoredHeld {
            sender: MemberId::from("desk".to_owned()),
            sender_space: Some(SpaceId::from("space-0".to_owned())),
            summary: "a call".to_owned(),
            queued_at: UnixTime::from_seconds(1),
        },
        StoredHeld {
            sender: MemberId::from("desk".to_owned()),
            sender_space: None,
            summary: "a call".to_owned(),
            queued_at: UnixTime::from_seconds(2),
        },
    ];
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredHeld {
    sender: MemberId,
    /// The space that sent it, none for its machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sender_space: Option<SpaceId>,
    summary: String,
    queued_at: UnixTime,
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
            if let Err(error) = self.store.write(move |tx| remove(tx, seq)).await {
                return log!("hub: could not drop a delivered call: {error:#}");
            }
        }
    }

    /// Let the held call `seq`, which never left, go with the next link.
    async fn release_claim(&self, seq: i64) {
        let released = self.store.write(move |tx| release(tx, seq)).await;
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
    let stored = StoredHeld {
        sender: held.sender.clone(),
        sender_space: held.sender_space.clone(),
        summary: held.summary.clone(),
        queued_at: now,
    };
    tx.execute(
        "INSERT INTO hub_queue (member_id, call, record, expires_at) VALUES (?1, ?2, ?3, ?4)",
        params![
            to,
            kept_messages::column(&held.call)?,
            Json::<HeldRecord>::new(stored),
            expires_at,
        ],
    )?;
    Ok(())
}

/// Claim the oldest call held for `member` that the hub has not sent and
/// that has not expired by `now`, with its place in the queue.
fn claim_first(tx: &Write<'_>, member: &MemberId, now: UnixTime) -> Result<Option<(i64, Lapsed)>> {
    while let Some(row) = oldest_unsent(tx, member, now)? {
        let seq = row.0;
        match decode(row) {
            Ok((seq, lapsed)) => {
                mark_delivering(tx, seq)?;
                return Ok(Some((seq, lapsed)));
            }
            Err(error) => {
                log!("hub: dropped a held call: {error:#}");
                remove(tx, seq)?;
            }
        }
    }
    Ok(None)
}

/// The oldest call held for `member` that the hub has not sent and that
/// has not expired by `now`.
fn oldest_unsent(tx: &Connection, member: &MemberId, now: UnixTime) -> Result<Option<Row>> {
    Ok(tx
        .query_row(
            &format!("SELECT {COLUMNS} FROM hub_queue WHERE member_id=?1 AND NOT delivering AND expires_at > ?2 ORDER BY seq LIMIT 1"),
            params![member, now],
            row,
        )
        .optional()?)
}

fn mark_delivering(tx: &Write<'_>, seq: i64) -> Result<()> {
    tx.execute("UPDATE hub_queue SET delivering=1 WHERE seq=?1", [seq])?;
    Ok(())
}

/// Take the calls held for `member` that the hub sent without hearing
/// back, oldest first, as when it stopped meanwhile.
fn take_claimed(tx: &Write<'_>, member: &MemberId) -> Result<Vec<Lapsed>> {
    Ok(readable(remove_claimed(tx, member)?))
}

/// Remove the calls held for `member` that the hub sent, returning them
/// oldest first.
fn remove_claimed(tx: &Write<'_>, member: &MemberId) -> Result<Vec<Row>> {
    let rows = tx
        .prepare(&format!(
            "DELETE FROM hub_queue WHERE member_id=?1 AND delivering RETURNING {COLUMNS}"
        ))?
        .query_map([member], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(oldest_first(rows))
}

fn release(tx: &Write<'_>, seq: i64) -> Result<()> {
    tx.execute("UPDATE hub_queue SET delivering=0 WHERE seq=?1", [seq])?;
    Ok(())
}

/// The columns [`row`] reads.
const COLUMNS: &str = "seq, member_id, call, record";

type Row = (i64, MemberId, Json<KeptMessage>, StoredHeld);

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    let stored = row.get::<_, Json<HeldRecord>>(3)?.into_inner();
    Ok((row.get(0)?, row.get(1)?, row.get(2)?, stored))
}

/// The held call `row` holds, with its place in the queue.
fn decode(row: Row) -> Result<(i64, Lapsed)> {
    let (seq, machine, call, stored) = row;
    let held = Held {
        sender: stored.sender,
        sender_space: stored.sender_space,
        call: kept_messages::read(call).with_context(|| format!("the call held as {seq}"))?,
        summary: stored.summary,
    };
    let lapsed = Lapsed {
        machine,
        held,
        queued_at: stored.queued_at,
    };
    Ok((seq, lapsed))
}

/// The held calls `rows` hold, leaving out and logging those this release
/// no longer reads.
fn readable(rows: Vec<Row>) -> Vec<Lapsed> {
    let decoded = rows.into_iter().map(decode);
    let readable = decoded.filter_map(|decoded| {
        decoded
            .inspect_err(|error| log!("hub: dropped a held call: {error:#}"))
            .ok()
    });
    readable.map(|(_, lapsed)| lapsed).collect()
}

/// The calls the hub holds for `member` that it took since `since`, but
/// those this release no longer reads.
pub(super) fn held_since(tx: &Connection, member: &MemberId, since: UnixTime) -> Result<Vec<Call>> {
    let calls = taken_since(held_calls(tx, member)?, since);
    Ok(calls
        .into_iter()
        .filter_map(|call| kept_messages::read(call).ok())
        .collect())
}

/// Each call the hub holds for `member`, with when it took it.
fn held_calls(tx: &Connection, member: &MemberId) -> Result<Vec<(Json<KeptMessage>, UnixTime)>> {
    let mut statement = tx.prepare("SELECT call, record FROM hub_queue WHERE member_id=?1")?;
    let rows = statement.query_map([member], |row| {
        let stored = row.get::<_, Json<HeldRecord>>(1)?.into_inner();
        Ok((row.get(0)?, stored.queued_at))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The calls of `held` the hub took since `since`, in their order.
fn taken_since<T>(held: Vec<(T, UnixTime)>, since: UnixTime) -> Vec<T> {
    (held.into_iter())
        .filter(|(_, queued_at)| *queued_at >= since)
        .map(|(call, _)| call)
        .collect()
}

fn remove(tx: &Write<'_>, seq: i64) -> Result<()> {
    tx.execute("DELETE FROM hub_queue WHERE seq=?1", [seq])?;
    Ok(())
}

/// Take the calls held past `now`, oldest first.
fn take_expired(tx: &Write<'_>, now: UnixTime) -> Result<Vec<Lapsed>> {
    Ok(readable(remove_expired(tx, now)?))
}

/// Remove the calls held past `now` that the hub is not sending, returning
/// them oldest first.
fn remove_expired(tx: &Write<'_>, now: UnixTime) -> Result<Vec<Row>> {
    let rows = tx
        .prepare(&format!(
            "DELETE FROM hub_queue WHERE expires_at <= ?1 AND NOT delivering RETURNING {COLUMNS}"
        ))?
        .query_map([now], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(oldest_first(rows))
}

/// `rows` in the order the hub queued them, which `RETURNING` does not keep.
fn oldest_first(mut rows: Vec<Row>) -> Vec<Row> {
    rows.sort_by_key(|row| row.0);
    rows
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
    for seq in held_for_space(unsent_calls(tx, from)?, id) {
        move_to(tx, seq, to)?;
    }
    Ok(())
}

/// Each call held for `member` that the hub is not sending, with its place
/// in the queue.
fn unsent_calls(tx: &Connection, member: &MemberId) -> Result<Vec<(i64, Json<KeptMessage>)>> {
    let mut statement =
        tx.prepare("SELECT seq, call FROM hub_queue WHERE member_id=?1 AND NOT delivering")?;
    let rows = statement.query_map([member], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The places of the calls of `calls` held for the space `id`.
fn held_for_space(calls: Vec<(i64, Json<KeptMessage>)>, id: &SpaceId) -> Vec<i64> {
    // A call this release no longer reads stays, for its delivery to drop.
    let readable = (calls.into_iter())
        .filter_map(|(seq, call)| Some((seq, kept_messages::read::<Call>(call).ok()?)));
    readable
        .filter(|(_, call)| held_for(call) == Some(id))
        .map(|(seq, _)| seq)
        .collect()
}

/// Hold the call at `seq` for `member` instead.
fn move_to(tx: &Write<'_>, seq: i64, member: &MemberId) -> Result<()> {
    tx.execute(
        "UPDATE hub_queue SET member_id=?2 WHERE seq=?1",
        params![seq, member],
    )?;
    Ok(())
}

/// Drop what the hub holds for `member`, which it revoked.
pub(super) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    tx.execute("DELETE FROM hub_queue WHERE member_id=?1", [member])?;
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
