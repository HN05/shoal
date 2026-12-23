//! Replays the traces of `specs/replica_push.qnt` against the batches a
//! machine keeps, its choice between them and a snapshot, and the hub's
//! rows. The replay plays the view, the link and the hub's store.
use std::{collections::VecDeque, sync::Arc};

use anyhow::{Context, Result};
use shoal_core::test_support::replay::{Action, Picks, Replay};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    change_log::Sequence,
    subscriptions::{
        catch_up::Delivery,
        changes::{Change, Changes, Member},
        cursors::{Cursor, LogId},
        records::{Record, ReportedSessions, RepositoryItems},
    },
    transcripts::ReportedSession,
};

use crate::kept_messages;
use crate::replica::{
    applying::{self, Held, Taken},
    deliveries,
    rows::StoredRow,
    view_batches::{Resume, ViewBatches},
};
use crate::time::UnixTime;

mod spec;

use spec::Spec;

const MACHINE: &str = "laptop";
/// The batches the spec's machine keeps.
const KEPT: usize = 2;

pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::new, observe, actions())
}

pub fn actions() -> [(&'static str, Action<Code>); 12] {
    [
        ("init", init),
        ("publish", publish),
        ("fallBehind", fall_behind),
        ("notice", notice),
        ("restart", restart),
        ("loseLink", lose_link),
        ("openLink", open_link),
        ("start", start),
        ("sendSnapshot", send),
        ("sendFirst", send),
        ("sendBatch", send),
        ("receive", receive),
    ]
}

pub struct Code {
    value: i64,
    /// The view's logs, the spec's numbers for which count from 1.
    logs: Vec<LogId>,
    sequence: i64,
    restarts: i64,
    batches: ViewBatches,
    missing: bool,
    lags: i64,
    changes: i64,
    open: bool,
    losses: i64,
    held: Option<Option<Cursor>>,
    started: bool,
    sent: Option<Cursor>,
    /// Whether the machine owes the hub its first delivery on the open link.
    owed: bool,
    /// The record as of the first delivery on the open link, and whether
    /// the machine then held every batch it published.
    as_of: spec::AsOf,
    /// Each delivery, and whether it is the first on the link.
    pushes: VecDeque<(Delivery, bool)>,
    row: Option<StoredRow>,
    pushed: Option<Cursor>,
    hub_sequence: i64,
    /// Whether the hub took a delivery on the open link.
    online: bool,
    caught: spec::Caught,
    row_changes: i64,
}

impl Code {
    fn new() -> Self {
        Self {
            value: 0,
            logs: vec![LogId::generate()],
            sequence: 0,
            restarts: 0,
            batches: following_view(),
            missing: false,
            lags: 0,
            changes: 0,
            open: false,
            losses: 0,
            held: None,
            started: false,
            sent: None,
            owed: false,
            as_of: spec::AsOf::NONE,
            pushes: VecDeque::new(),
            row: None,
            pushed: None,
            hub_sequence: 0,
            online: false,
            caught: spec::Caught::NOT,
            row_changes: 0,
        }
    }

    fn log(&self) -> &LogId {
        self.logs.last().expect("the view has a log")
    }

    fn number(&self, log: &LogId) -> i64 {
        let index = self.logs.iter().position(|held| held == log);
        index.map_or(0, |index| index as i64 + 1)
    }

    fn close_link(&mut self) {
        self.open = false;
        self.held = None;
        self.started = false;
        self.sent = None;
        self.owed = false;
        self.as_of = spec::AsOf::NONE;
        self.pushes.clear();
        self.online = false;
        self.caught = spec::Caught::NOT;
    }
}

/// The batches as they start to follow a view.
fn following_view() -> ViewBatches {
    let mut batches = ViewBatches::keeping(KEPT);
    batches.forget();
    batches
}

fn machine() -> MemberId {
    MemberId::from(MACHINE)
}

/// The machine's record, whose value is its number of sessions.
fn record(value: i64) -> Member {
    let session = ReportedSession {
        agent: shoal_protocol::agent::Agent::unchecked("claude".into()),
        session: "s".into(),
        execution: None,
        current: true,
        continued_from: None,
    };
    let space = SpaceId::from(MACHINE);
    Member {
        record: Record::Sessions(ReportedSessions {
            space_id: space.clone(),
            sessions: vec![session; usize::try_from(value).unwrap_or_default()],
        }),
        spaces: vec![space],
    }
}

fn value_of(member: &Member) -> i64 {
    match &member.record {
        Record::Sessions(record) => record.sessions.len() as i64,
        _ => 0,
    }
}

fn value_of_change(change: &Change) -> i64 {
    match change {
        Change::Put(member) => value_of(member),
        Change::Remove(_) => 0,
    }
}

fn change_to(value: i64) -> Change {
    match value {
        0 => Change::Remove(record(0).record.key()),
        value => Change::Put(Box::new(record(value))),
    }
}

/// A change to a record that holds no state.
fn other_change() -> Change {
    Change::Put(Box::new(Member {
        record: Record::OpenItems(RepositoryItems {
            repository_id: "r1".into(),
            read_at: None,
            error: None,
        }),
        spaces: Vec::new(),
    }))
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code::new();
    Ok(())
}

fn publish(code: &mut Code, picks: &Picks) -> Result<()> {
    let (value, state): (i64, bool) = (picks.get("v")?, picks.get("state")?);
    code.sequence += 1;
    let change = match state {
        true => {
            code.value = value;
            code.changes += 1;
            change_to(value)
        }
        false => other_change(),
    };
    if !code.missing {
        code.batches.received(&Arc::new(Changes {
            machine: Some(machine()),
            sequence: Sequence::new(code.sequence),
            changes: vec![change],
        }));
    }
    Ok(())
}

fn fall_behind(code: &mut Code, _: &Picks) -> Result<()> {
    code.missing = true;
    code.lags += 1;
    Ok(())
}

fn notice(code: &mut Code, _: &Picks) -> Result<()> {
    code.missing = false;
    code.batches.forget();
    Ok(())
}

fn restart(code: &mut Code, _: &Picks) -> Result<()> {
    code.restarts += 1;
    code.logs.push(LogId::generate());
    code.sequence = 0;
    code.batches = following_view();
    code.missing = false;
    code.close_link();
    Ok(())
}

fn lose_link(code: &mut Code, _: &Picks) -> Result<()> {
    code.close_link();
    code.losses += 1;
    Ok(())
}

fn open_link(code: &mut Code, _: &Picks) -> Result<()> {
    code.close_link();
    code.open = true;
    code.held = Some(code.pushed.clone());
    Ok(())
}

fn start(code: &mut Code, _: &Picks) -> Result<()> {
    code.sent = code.held.take().context("the hub sent no cursor")?;
    code.started = true;
    code.owed = true;
    Ok(())
}

/// Send what the kept batches decide: a snapshot, or the next batch, which
/// for the link's first delivery brings every kept one.
fn send(code: &mut Code, _: &Picks) -> Result<()> {
    send_with(code, |batches, sent, owed| match owed {
        true => batches.first(sent),
        false => batches.resume(sent),
    })
}

fn send_with(
    code: &mut Code,
    decide: impl Fn(&ViewBatches, Option<&Cursor>, bool) -> Resume,
) -> Result<()> {
    let first = code.owed;
    let mut whole = !code.missing;
    let delivery = match decide(&code.batches, code.sent.as_ref(), code.owed) {
        Resume::Snapshot => {
            whole = true;
            let cursor = Cursor {
                machine: Some(machine()),
                log: code.log().clone(),
                sequence: Sequence::new(code.sequence),
            };
            let forgotten = code.batches.want_snapshot();
            code.batches.snapshot_taken(forgotten, &cursor);
            let members = (code.value != 0).then(|| record(code.value));
            deliveries::snapshot(cursor, members.into_iter().collect())
        }
        Resume::Batches(batches) => {
            let next = batches.into_iter().next();
            next.context("the machine kept no batch to send")?
        }
    };
    code.sent = Some(delivery.cursor().clone());
    code.owed = false;
    if first {
        code.as_of = spec::AsOf {
            whole,
            value: code.value,
        };
    }
    code.pushes.push_back((delivery, first));
    Ok(())
}

fn receive(code: &mut Code, _: &Picks) -> Result<()> {
    let (delivery, first) = (code.pushes.pop_front()).context("nothing waits to reach the hub")?;
    let held: Held<'_> = (code.row.iter())
        .map(|row| ((row.kind.clone(), row.id.clone()), row))
        .collect();
    let sequence = Sequence::new(code.hub_sequence + 1);
    let now = UnixTime::from_seconds(1);
    let taken = applying::take(&held, code.pushed.as_ref(), delivery, sequence, now)?;
    code.online |= taken.continues();
    match taken {
        Taken::Applied { rows, pushed } => {
            code.pushed = Some(pushed);
            if let Some(row) = rows.into_iter().last() {
                code.hub_sequence = sequence.get();
                code.row_changes += 1;
                code.row = Some(row);
            }
        }
        Taken::Held => {}
        Taken::Refused => {
            code.close_link();
            return Ok(());
        }
    }
    if first {
        code.caught = spec::Caught {
            taken: true,
            row: row_of(code).0,
        };
    }
    Ok(())
}

fn observe(code: &Code) -> Spec {
    let cursor = |cursor: Option<&Cursor>| {
        cursor.map_or(spec::Cursor::NONE, |cursor| spec::Cursor {
            log: code.number(&cursor.log),
            sequence: cursor.sequence.get(),
        })
    };
    let (row, row_sequence) = row_of(code);
    Spec {
        value: code.value,
        log: code.logs.len() as i64,
        sequence: code.sequence,
        restarts: code.restarts,
        kept: (code.batches.kept())
            .map(|(sequence, changes)| spec::Batch {
                sequence: sequence.get(),
                value: changes.last().map(value_of_change).unwrap_or_default(),
            })
            .collect(),
        from: code.batches.kept_from().map_or(-1, Sequence::get),
        wanted: code.batches.wanted(),
        missing: code.missing,
        lags: code.lags,
        open: code.open,
        losses: code.losses,
        held: code.held.iter().map(|held| cursor(held.as_ref())).collect(),
        started: code.started,
        sent: cursor(code.sent.as_ref()),
        owed: code.owed,
        as_of: code.as_of,
        pushes: (code.pushes.iter())
            .map(|(delivery, first)| {
                observe_delivery(delivery, cursor(Some(delivery.cursor())), *first)
            })
            .collect(),
        row,
        row_sequence,
        pushed: cursor(code.pushed.as_ref()),
        hub_sequence: code.hub_sequence,
        online: code.online,
        caught: code.caught,
        changes: code.changes,
        row_changes: code.row_changes,
    }
}

/// The value of the hub's row and the number of its last change.
fn row_of(code: &Code) -> (i64, i64) {
    code.row.as_ref().map_or((0, 0), |row| {
        let change: Change = kept_messages::take(&row.change).expect("a row of this release");
        (value_of_change(&change), row.sequence.get())
    })
}

fn observe_delivery(delivery: &Delivery, cursor: spec::Cursor, first: bool) -> spec::Delivery {
    let (snapshot, after, changed, value) = match delivery {
        Delivery::Snapshot { members, .. } => (true, 0, true, members.first().map_or(0, value_of)),
        Delivery::Batch { after, changes, .. } => {
            let value = changes.last().map(value_of_change).unwrap_or_default();
            (false, after.get(), !changes.is_empty(), value)
        }
    };
    spec::Delivery {
        snapshot,
        after,
        cursor,
        changed,
        value,
        first,
    }
}

#[cfg(test)]
mod tests;
