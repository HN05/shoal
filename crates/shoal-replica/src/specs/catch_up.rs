//! Replays the traces of `specs/catch_up.qnt` against the catch-up session
//! and the hub's answer. The replay plays the hub, its members and the link,
//! and keeps the hub's state in the spec's terms.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use anyhow::{Context, Result, bail};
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
    session::{Freshness, Held, Session},
};

mod spec;

use spec::Spec;

const MACHINES: [&str; 2] = ["m1", "m2"];

pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::new, observe, actions())
}

pub fn actions() -> [(&'static str, Action<Code>); 20] {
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
        ("restartMember", restart_member),
        ("updateNetwork", update_network),
        ("mark", mark),
        ("answer", answer_oldest),
        ("receive", receive),
        ("receiveListing", receive_listing),
        ("receiveUnreadable", receive_unreadable),
        ("forward", forward),
        ("list", list),
    ]
}

pub struct Code {
    hub: Hub,
    open: bool,
    losses: i64,
    requests: VecDeque<CatchUp>,
    news: VecDeque<News>,
    /// Whether the rows changed since the hub last forwarded them.
    pending: bool,
    /// The listing the hub last sent on the open link.
    listed: spec::Listing,
    session: Session,
    replica: Replica,
    /// The outline of each record, which an update leaves.
    outlines: BTreeMap<String, i64>,
    /// How far the hub held each machine when the session last took a
    /// listing that names it online after it was not.
    returned: BTreeMap<String, spec::Cursor>,
    stored: Stored,
    restarts: i64,
}

/// What the member's store keeps: the records with their outlines, and how
/// far it holds each machine.
#[derive(Clone, Default)]
struct Stored {
    records: Replica,
    outlines: BTreeMap<String, i64>,
    held: Vec<Held>,
}

/// What the hub writes on the stream, with a listing in the spec's terms.
enum News {
    Delivered(Delivery),
    Listed(spec::Sent),
    Unreadable(MemberId),
}

/// The hub as the spec models it, with the log each of its log numbers
/// stands for.
struct Hub {
    logs: Vec<LogId>,
    sequence: i64,
    rows: BTreeMap<String, spec::Row>,
    expired: BTreeMap<String, i64>,
    readable: BTreeMap<String, bool>,
    members: BTreeSet<String>,
    departed: BTreeSet<String>,
    reach: BTreeMap<String, spec::Reach>,
    sent: BTreeMap<String, i64>,
    unread: BTreeSet<String>,
    now: i64,
}

impl Code {
    fn new() -> Self {
        Self {
            hub: Hub::new(),
            open: false,
            losses: 0,
            requests: VecDeque::new(),
            news: VecDeque::new(),
            pending: false,
            listed: no_listing(),
            session: Session::default(),
            replica: Replica::default(),
            outlines: by_machine(|_| 0),
            returned: by_machine(|_| spec::Cursor::NONE),
            stored: Stored {
                outlines: by_machine(|_| 0),
                ..Stored::default()
            },
            restarts: 0,
        }
    }

    /// Store what the step left.
    fn store(&mut self) {
        let now = UnixTime::from_seconds(self.hub.now);
        self.outlines = by_machine(|m| self.outline(m));
        self.stored = Stored {
            records: self.replica.clone(),
            outlines: self.outlines.clone(),
            held: self.session.held(now).collect(),
        };
    }

    /// The outline of `m`'s record, or the last one while the member holds
    /// no records of a machine the hub lists.
    fn outline(&self, m: &str) -> i64 {
        match self.session.source(Some(&MemberId::from(m))) {
            None => 0,
            Some(source) if source.state.is_none() => self.outlines[m],
            Some(_) => self.replica.get(&key(m)).map_or(0, value_of),
        }
    }

    fn close(&mut self) {
        self.open = false;
        self.requests.clear();
        self.news.clear();
        self.pending = false;
        self.listed = no_listing();
        self.hub.sent.values_mut().for_each(|sent| *sent = -1);
        self.hub.unread.clear();
    }
}

impl Hub {
    fn new() -> Self {
        Self {
            logs: vec![LogId::generate()],
            sequence: 0,
            rows: by_machine(|_| spec::Row::NONE),
            expired: by_machine(|_| 0),
            readable: by_machine(|_| true),
            members: BTreeSet::new(),
            departed: BTreeSet::new(),
            reach: by_machine(|_| spec::Reach::Online),
            sent: by_machine(|_| -1),
            unread: BTreeSet::new(),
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

    /// The listing the hub sends now.
    fn listing(&self) -> spec::Listing {
        let reach = by_machine(|m| match self.members.contains(m) {
            true => self.reach[m],
            false => spec::Reach::Online,
        });
        spec::Listing {
            members: self.members.clone(),
            reach,
        }
    }

    fn sent_listing(&self) -> News {
        News::Listed(spec::Sent {
            listing: self.listing(),
            log: self.logs.len() as i64,
            through: by_machine(|m| self.rows[m].sequence),
        })
    }

    fn cursor(&self, machine: &str, sequence: i64) -> Cursor {
        Cursor {
            machine: Some(MemberId::from(machine)),
            log: self.log().clone(),
            sequence: Sequence::new(sequence),
        }
    }
}

fn no_listing() -> spec::Listing {
    spec::Listing {
        members: BTreeSet::new(),
        reach: by_machine(|_| spec::Reach::Online),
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
    hub.rows.insert(m, row);
    code.pending |= code.open;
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
    Ok(())
}

fn leave(code: &mut Code, picks: &Picks) -> Result<()> {
    let m = machine(picks)?;
    let hub = &mut code.hub;
    hub.members.remove(&m);
    hub.departed.insert(m.clone());
    hub.rows.insert(m.clone(), spec::Row::NONE);
    hub.unread.remove(&m);
    hub.readable.insert(m.clone(), true);
    hub.sent.insert(m, -1);
    Ok(())
}

fn go_away(code: &mut Code, picks: &Picks) -> Result<()> {
    let away = spec::Reach::Away(code.hub.now);
    code.hub.reach.insert(machine(picks)?, away);
    Ok(())
}

/// The machine pushes again, and the hub lists it online once it took the
/// first delivery, which holds `v`. The hub keeps a record it could not read
/// anew.
fn come_back(code: &mut Code, picks: &Picks) -> Result<()> {
    let (m, value): (String, i64) = (machine(picks)?, picks.get("v")?);
    let hub = &mut code.hub;
    let read_again = !of(&hub.readable, &m)?;
    if of(&hub.rows, &m)?.value != value || (read_again && value != 0) {
        hub.sequence += 1;
        let row = spec::Row {
            kept: true,
            value,
            sequence: hub.sequence,
        };
        hub.rows.insert(m.clone(), row);
        code.pending |= code.open;
    }
    code.pending |= read_again && code.open;
    hub.readable.insert(m.clone(), true);
    hub.reach.insert(m, spec::Reach::Online);
    Ok(())
}

fn tick(code: &mut Code, _: &Picks) -> Result<()> {
    code.hub.now += 1;
    Ok(())
}

fn lose_link(code: &mut Code, _: &Picks) -> Result<()> {
    code.close();
    code.losses += 1;
    code.session.lost(UnixTime::from_seconds(code.hub.now));
    code.store();
    Ok(())
}

/// The member's daemon starts from its store.
fn restart_member(code: &mut Code, _: &Picks) -> Result<()> {
    code.close();
    code.restarts += 1;
    code.session = Session::restored(code.stored.held.clone());
    code.replica = code.stored.records.clone();
    code.outlines = code.stored.outlines.clone();
    Ok(())
}

/// The hub and the member move to another release, which reads neither the
/// hub's rows nor the member's records.
fn update_network(code: &mut Code, _: &Picks) -> Result<()> {
    code.close();
    let hub = &mut code.hub;
    hub.logs.push(LogId::generate());
    for m in &hub.members {
        hub.readable.insert(m.clone(), false);
        if hub.reach[m] == spec::Reach::Online {
            hub.reach.insert(m.clone(), spec::Reach::Away(hub.now));
        }
    }
    code.stored.records = Replica::default();
    for held in &mut code.stored.held {
        held.cursor = None;
    }
    code.session = Session::restored(code.stored.held.clone());
    code.replica = Replica::default();
    code.outlines = code.stored.outlines.clone();
    Ok(())
}

fn mark(code: &mut Code, _: &Picks) -> Result<()> {
    code.store();
    Ok(())
}

fn open_link(code: &mut Code, _: &Picks) -> Result<()> {
    code.open = true;
    code.requests = code.session.opened().into();
    code.news = [code.hub.sent_listing()].into();
    code.listed = code.hub.listing();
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
    hub.readable
        .values_mut()
        .for_each(|readable| *readable = true);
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
    if !of(&hub.readable, m)? {
        hub.unread.insert(m.to_owned());
        code.news.push_back(News::Unreadable(machine.clone()));
        return Ok(());
    }
    let delivery = hub.answered(m, &request, decide)?;
    code.news.push_back(News::Delivered(delivery));
    hub.sent.insert(m.to_owned(), hub.sequence);
    Ok(())
}

/// The hub's forward of the rows that changed since it last sent each
/// machine whose catch-up it answered, as it answers a catch-up from there,
/// and a snapshot of each machine it reads again.
fn forward(code: &mut Code, _: &Picks) -> Result<()> {
    forward_with(code, answer)
}

fn forward_with(code: &mut Code, decide: fn(&CatchUp, &Served) -> Answer) -> Result<()> {
    code.pending = false;
    let hub = &mut code.hub;
    for m in MACHINES {
        let sent = of(&hub.sent, m)?;
        let read_again = hub.unread.contains(m) && of(&hub.readable, m)?;
        let request = match read_again {
            true => CatchUp::Snapshot(Some(MemberId::from(m))),
            false if hub.members.contains(m) && sent >= 0 => CatchUp::After(hub.cursor(m, sent)),
            false => continue,
        };
        hub.unread.retain(|unread| !read_again || unread != m);
        let delivery = hub.answered(m, &request, decide)?;
        if let Delivery::Batch { changes, .. } = &delivery
            && changes.is_empty()
        {
            continue;
        }
        code.news.push_back(News::Delivered(delivery));
        hub.sent.insert(m.to_owned(), hub.sequence);
    }
    Ok(())
}

/// The listing changed since the hub last sent one: it forwards the rows
/// that changed, then sends the listing.
fn list(code: &mut Code, _: &Picks) -> Result<()> {
    forward_with(code, answer)?;
    code.news.push_back(code.hub.sent_listing());
    code.listed = code.hub.listing();
    Ok(())
}

impl Hub {
    /// What answers `request` of `m` from its row, through the log's last
    /// number, as `decide` decides it.
    fn answered(
        &self,
        m: &str,
        request: &CatchUp,
        decide: fn(&CatchUp, &Served) -> Answer,
    ) -> Result<Delivery> {
        let served = Served {
            log: self.log().clone(),
            expired_through: Sequence::new(of(&self.expired, m)?),
        };
        let row = of(&self.rows, m)?;
        let cursor = self.cursor(m, self.sequence);
        Ok(match decide(request, &served) {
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
        })
    }
}

fn receive(code: &mut Code, _: &Picks) -> Result<()> {
    let Some(News::Delivered(delivery)) = code.news.pop_front() else {
        bail!("no delivery comes first");
    };
    let outcome = code.session.delivered(delivery, &mut code.replica);
    if !outcome.changes.is_empty() {
        code.store();
    }
    code.requests.extend(outcome.catch_up);
    Ok(())
}

fn receive_unreadable(code: &mut Code, _: &Picks) -> Result<()> {
    let Some(News::Unreadable(machine)) = code.news.pop_front() else {
        bail!("no unreadable machine comes first");
    };
    code.session.unreadable(Some(&machine));
    Ok(())
}

fn receive_listing(code: &mut Code, _: &Picks) -> Result<()> {
    let Some(News::Listed(sent)) = code.news.pop_front() else {
        bail!("no listing comes first");
    };
    let listed = &sent.listing;
    for m in MACHINES {
        let online = |reach: Option<spec::Reach>| reach == Some(spec::Reach::Online);
        let was = online(observe_reach(code, m));
        let now = listed.members.contains(m) && online(listed.reach.get(m).copied());
        if now && !was {
            let through = spec::Cursor {
                log: sent.log,
                sequence: of(&sent.through, m)?,
            };
            code.returned.insert(m.to_owned(), through);
        }
    }
    let listing = (listed.members.iter())
        .map(|m| {
            Ok((
                Some(MemberId::from(m.as_str())),
                reach_of(of(&listed.reach, m)?),
            ))
        })
        .collect::<Result<_>>()?;
    let outcome = code.session.listed(listing, &mut code.replica);
    code.store();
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
        readable: hub.readable.clone(),
        members: hub.members.clone(),
        departed: hub.departed.clone(),
        reach: hub.reach.clone(),
        sent: hub.sent.clone(),
        unread: hub.unread.clone(),
        now: hub.now,
        open: code.open,
        losses: code.losses,
        requests: (code.requests.iter())
            .map(|request| observe_catch_up(hub, request))
            .collect(),
        news: (code.news.iter())
            .map(|news| match news {
                News::Delivered(delivery) => spec::News::Delivered(observe_delivery(hub, delivery)),
                News::Listed(sent) => spec::News::Listed(sent.clone()),
                News::Unreadable(machine) => spec::News::Unreadable(machine_name(Some(machine))),
            })
            .collect(),
        pending: code.pending,
        listed: code.listed.clone(),
        sources: by_machine(|m| observe_source(code, m)),
        replica: by_machine(|m| code.replica.get(&key(m)).map_or(0, value_of)),
        outlines: code.outlines.clone(),
        returned: code.returned.clone(),
        stored: by_machine(|m| observe_stored(code, m)),
        restarts: code.restarts,
    }
}

fn observe_stored(code: &Code, m: &str) -> spec::Stored {
    let machine = Some(MemberId::from(m));
    let held = (code.stored.held.iter()).find(|held| held.machine == machine);
    held.map_or(spec::Stored::NONE, |held| spec::Stored {
        held: true,
        cursor: (held.cursor.as_ref()).map_or(spec::Cursor::NONE, |cursor| {
            observe_cursor(&code.hub, cursor)
        }),
        value: code.stored.records.get(&key(m)).map_or(0, value_of),
        outline: code.stored.outlines[m],
        last_current: held.last_current.seconds(),
    })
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

/// How the session reaches `m`; none while it lists no such machine.
fn observe_reach(code: &Code, m: &str) -> Option<spec::Reach> {
    let source = observe_source(code, m);
    source.listed.then_some(source.reach)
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
