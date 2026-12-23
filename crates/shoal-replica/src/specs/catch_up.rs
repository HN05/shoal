//! Replays the traces of `specs/catch_up.qnt` against the catch-up session
//! and the hub's answer. The replay plays the hub, its members and the link,
//! and keeps the hub's state in the spec's terms.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use anyhow::{Context, Result};
use shoal_core::test_support::replay::{Action, Picks, Replay};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    change_log::Sequence,
    subscriptions::{
        catch_up::{CatchUp, Delivery, Reach},
        changes::{Change, Member},
        cursors::{Cursor, LogId},
        records::{Record, ReportedSessions},
        replica::{CopyKey, Replica},
    },
    transcripts::ReportedSession,
};
use shoal_time::UnixTime;

use crate::{
    catch_up::{Answer, Served, answer},
    session::{Freshness, Session},
};

mod spec;

use spec::Spec;

const MACHINES: [&str; 2] = ["m1", "m2"];

pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::new, observe, actions())
}

pub fn actions() -> [(&'static str, Action<Code>); 14] {
    [
        ("init", init),
        ("change", change),
        ("expire", expire),
        ("join", join),
        ("leave", leave),
        ("goAway", go_away),
        ("comeBack", come_back),
        ("tick", tick),
        ("loseLink", lose_link),
        ("openLink", open_link),
        ("restartHub", restart_hub),
        ("answer", answer_oldest),
        ("receive", receive),
        ("receiveListing", receive_listing),
    ]
}

pub struct Code {
    hub: Hub,
    open: bool,
    losses: i64,
    requests: VecDeque<CatchUp>,
    deliveries: VecDeque<Delivery>,
    listing: bool,
    session: Session,
    replica: Replica,
}

/// The hub as the spec models it, with the log each of its log numbers
/// stands for.
struct Hub {
    logs: Vec<LogId>,
    sequence: i64,
    rows: BTreeMap<String, spec::Row>,
    expired: BTreeMap<String, i64>,
    members: BTreeSet<String>,
    departed: BTreeSet<String>,
    reach: BTreeMap<String, spec::Reach>,
    sent: BTreeMap<String, i64>,
    now: i64,
}

impl Code {
    fn new() -> Self {
        Self {
            hub: Hub::new(),
            open: false,
            losses: 0,
            requests: VecDeque::new(),
            deliveries: VecDeque::new(),
            listing: false,
            session: Session::default(),
            replica: Replica::default(),
        }
    }
}

impl Hub {
    fn new() -> Self {
        Self {
            logs: vec![LogId::generate()],
            sequence: 0,
            rows: by_machine(|_| spec::Row::NONE),
            expired: by_machine(|_| 0),
            members: BTreeSet::new(),
            departed: BTreeSet::new(),
            reach: by_machine(|_| spec::Reach::Online),
            sent: by_machine(|_| -1),
            now: 0,
        }
    }

    fn log(&self) -> &LogId {
        self.logs.last().expect("the hub has a log")
    }

    fn number(&self, log: &LogId) -> i64 {
        let index = self.logs.iter().position(|held| held == log);
        index.map_or(0, |index| index as i64 + 1)
    }

    fn cursor(&self, machine: &str, sequence: i64) -> Cursor {
        Cursor {
            machine: Some(MemberId::from(machine)),
            log: self.log().clone(),
            sequence: Sequence::new(sequence),
        }
    }
}

fn by_machine<T>(value: impl Fn(&str) -> T) -> BTreeMap<String, T> {
    MACHINES.map(|m| (m.to_owned(), value(m))).into()
}

fn of<T: Copy>(map: &BTreeMap<String, T>, machine: &str) -> Result<T> {
    map.get(machine).copied().context("no such machine")
}

fn machine(picks: &Picks) -> Result<String> {
    picks.get("m")
}

fn space(machine: &str) -> SpaceId {
    SpaceId::from(machine.to_owned())
}

/// A machine's record, whose value is its number of sessions.
fn record(machine: &str, value: i64) -> Member {
    let session = ReportedSession {
        agent: shoal_protocol::agent::Agent::unchecked("claude".into()),
        session: "s".into(),
        execution: None,
        current: true,
        continued_from: None,
    };
    let sessions = vec![session; usize::try_from(value).unwrap_or_default()];
    Member {
        record: Record::Sessions(ReportedSessions {
            space_id: space(machine),
            sessions,
        }),
        spaces: vec![space(machine)],
    }
}

fn key(machine: &str) -> CopyKey {
    let member = MemberId::from(machine);
    CopyKey::new(Some(&member), record(machine, 0).record.key())
}

fn value_of(member: &Member) -> i64 {
    match &member.record {
        Record::Sessions(record) => record.sessions.len() as i64,
        _ => 0,
    }
}

fn change_to(machine: &str, value: i64) -> Change {
    match value {
        0 => Change::Remove(key(machine).record),
        value => Change::Put(Box::new(record(machine, value))),
    }
}

fn reach_of(reach: spec::Reach) -> Reach {
    match reach {
        spec::Reach::Online => Reach::Online,
        spec::Reach::Away(since) => Reach::Away {
            since: UnixTime::from_seconds(since),
        },
    }
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code::new();
    Ok(())
}

fn change(code: &mut Code, picks: &Picks) -> Result<()> {
    let (m, value): (String, i64) = (machine(picks)?, picks.get("v")?);
    let hub = &mut code.hub;
    hub.sequence += 1;
    let row = spec::Row {
        kept: true,
        value,
        sequence: hub.sequence,
    };
    hub.rows.insert(m.clone(), row);
    let sent = of(&hub.sent, &m)?;
    if code.open && sent >= 0 {
        code.deliveries.push_back(Delivery::Batch {
            after: Sequence::new(sent),
            cursor: hub.cursor(&m, hub.sequence),
            changes: vec![change_to(&m, value)],
        });
        hub.sent.insert(m, hub.sequence);
    }
    Ok(())
}

fn expire(code: &mut Code, picks: &Picks) -> Result<()> {
    let m = machine(picks)?;
    let row = of(&code.hub.rows, &m)?;
    code.hub.rows.insert(m.clone(), spec::Row::NONE);
    code.hub.expired.insert(m, row.sequence);
    Ok(())
}

fn join(code: &mut Code, picks: &Picks) -> Result<()> {
    let m = machine(picks)?;
    code.hub.members.insert(m.clone());
    code.hub.reach.insert(m, spec::Reach::Online);
    code.listing |= code.open;
    Ok(())
}

fn leave(code: &mut Code, picks: &Picks) -> Result<()> {
    let m = machine(picks)?;
    let hub = &mut code.hub;
    hub.members.remove(&m);
    hub.departed.insert(m.clone());
    hub.rows.insert(m.clone(), spec::Row::NONE);
    hub.sent.insert(m, -1);
    code.listing |= code.open;
    Ok(())
}

fn go_away(code: &mut Code, picks: &Picks) -> Result<()> {
    let away = spec::Reach::Away(code.hub.now);
    code.hub.reach.insert(machine(picks)?, away);
    code.listing |= code.open;
    Ok(())
}

fn come_back(code: &mut Code, picks: &Picks) -> Result<()> {
    code.hub.reach.insert(machine(picks)?, spec::Reach::Online);
    code.listing |= code.open;
    Ok(())
}

fn tick(code: &mut Code, _: &Picks) -> Result<()> {
    code.hub.now += 1;
    Ok(())
}

fn lose_link(code: &mut Code, _: &Picks) -> Result<()> {
    code.open = false;
    code.losses += 1;
    code.requests.clear();
    code.deliveries.clear();
    code.listing = false;
    code.hub.sent.values_mut().for_each(|sent| *sent = -1);
    code.session.lost(UnixTime::from_seconds(code.hub.now));
    Ok(())
}

fn open_link(code: &mut Code, _: &Picks) -> Result<()> {
    code.open = true;
    code.requests = code.session.opened().into();
    code.listing = true;
    Ok(())
}

fn restart_hub(code: &mut Code, _: &Picks) -> Result<()> {
    let hub = &mut code.hub;
    hub.logs.push(LogId::generate());
    hub.sequence = 1;
    for row in hub.rows.values_mut() {
        *row = match row.kept && row.value != 0 {
            true => spec::Row {
                sequence: 1,
                ..*row
            },
            false => spec::Row::NONE,
        };
    }
    hub.expired.values_mut().for_each(|expired| *expired = 0);
    Ok(())
}

fn answer_oldest(code: &mut Code, _: &Picks) -> Result<()> {
    answer_with(code, answer)
}

/// The hub's answer to the oldest catch-up, as `decide` decides it.
fn answer_with(code: &mut Code, decide: fn(&CatchUp, &Served) -> Answer) -> Result<()> {
    let request = code.requests.pop_front().context("no catch-up waits")?;
    let machine = request.machine().context("a catch-up of no machine")?;
    let m = machine.as_str();
    let hub = &mut code.hub;
    if !hub.members.contains(m) {
        return Ok(());
    }
    let served = Served {
        log: hub.log().clone(),
        expired_through: Sequence::new(of(&hub.expired, m)?),
    };
    let row = of(&hub.rows, m)?;
    let cursor = hub.cursor(m, hub.sequence);
    let delivery = match decide(&request, &served) {
        Answer::After(after) => Delivery::Batch {
            after,
            cursor,
            changes: (row.kept && row.sequence > after.get())
                .then(|| change_to(m, row.value))
                .into_iter()
                .collect(),
        },
        Answer::Snapshot => Delivery::Snapshot {
            cursor,
            members: (row.value != 0)
                .then(|| record(m, row.value))
                .into_iter()
                .collect(),
        },
    };
    code.deliveries.push_back(delivery);
    hub.sent.insert(m.to_owned(), hub.sequence);
    Ok(())
}

fn receive(code: &mut Code, _: &Picks) -> Result<()> {
    let delivery = code.deliveries.pop_front().context("nothing to receive")?;
    let outcome = code.session.delivered(delivery, &mut code.replica);
    code.requests.extend(outcome.catch_up);
    Ok(())
}

fn receive_listing(code: &mut Code, _: &Picks) -> Result<()> {
    code.listing = false;
    let listing = (code.hub.members.iter())
        .map(|m| {
            Ok((
                Some(MemberId::from(m.as_str())),
                reach_of(of(&code.hub.reach, m)?),
            ))
        })
        .collect::<Result<_>>()?;
    let outcome = code.session.listed(listing, &mut code.replica);
    code.requests.extend(outcome.catch_up);
    Ok(())
}

fn observe(code: &Code) -> Spec {
    let hub = &code.hub;
    Spec {
        log: hub.logs.len() as i64,
        sequence: hub.sequence,
        rows: hub.rows.clone(),
        expired: hub.expired.clone(),
        members: hub.members.clone(),
        departed: hub.departed.clone(),
        reach: hub.reach.clone(),
        sent: hub.sent.clone(),
        now: hub.now,
        open: code.open,
        losses: code.losses,
        requests: (code.requests.iter())
            .map(|request| observe_catch_up(hub, request))
            .collect(),
        deliveries: (code.deliveries.iter())
            .map(|delivery| observe_delivery(hub, delivery))
            .collect(),
        listing: code.listing,
        sources: by_machine(|m| observe_source(code, m)),
        replica: by_machine(|m| code.replica.get(&key(m)).map_or(0, value_of)),
    }
}

fn observe_cursor(hub: &Hub, cursor: &Cursor) -> spec::Cursor {
    spec::Cursor {
        log: hub.number(&cursor.log),
        sequence: cursor.sequence.get(),
    }
}

fn machine_name(machine: Option<&MemberId>) -> String {
    machine.map(|m| m.as_str().to_owned()).unwrap_or_default()
}

fn observe_catch_up(hub: &Hub, catch_up: &CatchUp) -> spec::CatchUp {
    let (snapshot, cursor) = match catch_up {
        CatchUp::After(cursor) => (false, observe_cursor(hub, cursor)),
        CatchUp::Snapshot(_) => (true, spec::Cursor::NONE),
    };
    spec::CatchUp {
        machine: machine_name(catch_up.machine()),
        snapshot,
        cursor,
    }
}

fn observe_delivery(hub: &Hub, delivery: &Delivery) -> spec::Delivery {
    let cursor = delivery.cursor();
    let (snapshot, after, changed, value) = match delivery {
        Delivery::Snapshot { members, .. } => (true, 0, true, members.first().map_or(0, value_of)),
        Delivery::Batch { after, changes, .. } => {
            let value = changes.first().map_or(0, |change| match change {
                Change::Put(member) => value_of(member),
                Change::Remove(_) => 0,
            });
            (false, after.get(), !changes.is_empty(), value)
        }
    };
    spec::Delivery {
        machine: machine_name(cursor.machine.as_ref()),
        snapshot,
        after,
        cursor: observe_cursor(hub, cursor),
        changed,
        value,
    }
}

fn observe_source(code: &Code, m: &str) -> spec::Source {
    let machine = MemberId::from(m);
    let Some(source) = code.session.source(Some(&machine)) else {
        return spec::Source::UNLISTED;
    };
    spec::Source {
        listed: true,
        reach: match source.reach {
            Reach::Online => spec::Reach::Online,
            Reach::Away { since } => spec::Reach::Away(since.seconds()),
        },
        cursor: (source.state.as_ref()).map_or(spec::Cursor::NONE, |cursor| {
            observe_cursor(&code.hub, cursor)
        }),
        caught_up: source.caught_up,
        awaiting: source.awaiting,
        freshness: match code.session.freshness(Some(&machine)) {
            None => spec::Freshness::Unknown,
            Some(Freshness::Current) => spec::Freshness::Current,
            Some(Freshness::Stale { last_current }) => {
                spec::Freshness::Stale(last_current.seconds())
            }
        },
    }
}

#[cfg(test)]
mod tests;
