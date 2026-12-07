use std::path::Path;
use std::time::Duration;

use super::*;
use crate::test_support::{journal, migrated, seeds, write};
use shoal_protocol::events::{
    AgentStateEvent, EventDetails, ItemActivityEvent, ItemActivityUpdate,
};
use shoal_protocol::forge::{items::link::LinkKind, updates::UpdateKind};
use shoal_protocol::time::UnixTime;

/// Spaces that reached the bound, as their records keep them.
pub(super) fn reached() -> Vec<StoredReached> {
    vec![
        StoredReached {
            space_id: "busy".into(),
            kind: BoundedKind::AgentState,
            alerted: false,
        },
        StoredReached {
            space_id: "heard".into(),
            kind: BoundedKind::ItemActivity,
            alerted: true,
        },
        StoredReached {
            space_id: "chatty".into(),
            kind: BoundedKind::ProgressChanged,
            alerted: false,
        },
    ]
}

/// The bound of these tests.
const KEPT: i64 = 3;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

fn event(space: &str, event: SpaceEvent) -> EventDetails {
    shoal_protocol::test_support::workspace_event(space, space, Path::new("/work"), event)
}

fn turn() -> SpaceEvent {
    SpaceEvent::AgentState {
        agent_state: AgentStateEvent { state: None },
    }
}

fn activity(kind: UpdateKind) -> SpaceEvent {
    SpaceEvent::ItemActivity {
        item_activity: Box::new(ItemActivityEvent {
            kind: LinkKind::Pr,
            url: "https://forge.example/team/repo/pulls/7".into(),
            update: ItemActivityUpdate {
                kind,
                message: "m".into(),
            },
        }),
    }
}

/// Journal `recorded` of `space` at `at`, and return its sequence number.
fn journaled(db: &Connection, space: &str, recorded: SpaceEvent, at: UnixTime) -> Result<Sequence> {
    let id = seeds::space_event_at(db, &event(space, recorded), at)?;
    Ok(Sequence::new(id))
}

#[test]
fn a_space_past_the_bound_drops_its_oldest_events_of_that_kind() -> Result<()> {
    let mut db = migrated()?;
    let db = &write(&mut db)?;
    journal::clear(db)?;
    let (packed, now) = (UnixTime::from_seconds(0) + DAY, UnixTime::now());
    // Packing moves the oldest into a block, which the count reads too.
    let mut turns = Vec::new();
    for _ in 0..2 {
        turns.push(journaled(db, "busy", turn(), packed)?);
    }
    crate::log::pack_all(db, now)?;
    for _ in 0..KEPT {
        turns.push(journaled(db, "busy", turn(), now)?);
        journaled(db, "calm", turn(), now)?;
    }
    journaled(db, "busy", SpaceEvent::Renamed, now)?;

    let past = past_bound(db, KEPT)?;

    assert_eq!(
        past,
        [PastBound {
            space: "busy".into(),
            kind: BoundedKind::AgentState,
            dropped: turns[..2].to_vec(),
        }]
    );
    drop_past(db, &past[0])?;
    let kinds = journal::kinds(db, &"busy".into())?;
    assert_eq!(kinds.len(), 4, "{kinds:?}");
    let pruned: i64 = db.query_row("SELECT id FROM journal_pruned", [], |row| row.get(0))?;
    assert_eq!(pruned, turns[1].get());
    Ok(())
}

#[test]
fn an_item_s_closing_merging_and_reopening_stay_past_the_bound() -> Result<()> {
    let mut db = migrated()?;
    let db = &write(&mut db)?;
    journal::clear(db)?;
    let now = UnixTime::now();
    let comment = journaled(db, "busy", activity(UpdateKind::Comment), now)?;
    for kind in [UpdateKind::Merged, UpdateKind::Closed, UpdateKind::Reopened] {
        journaled(db, "busy", activity(kind), now)?;
    }
    for _ in 0..KEPT {
        journaled(db, "busy", activity(UpdateKind::Comment), now)?;
    }

    let past = past_bound(db, KEPT)?;

    let dropped: Vec<_> = past.iter().flat_map(|past| past.dropped.clone()).collect();
    assert_eq!(dropped, [comment]);
    Ok(())
}

#[test]
fn a_space_that_reaches_the_bound_waits_for_its_alert_once() -> Result<()> {
    let mut db = migrated()?;
    let db = &write(&mut db)?;
    journal::clear(db)?;
    let now = UnixTime::now();
    for _ in 0..KEPT + 2 {
        journaled(db, "busy", turn(), now)?;
    }
    let past = past_bound(db, KEPT)?;
    let reached = Reached {
        space: "busy".into(),
        kind: BoundedKind::AgentState,
    };

    // The write that drops events records the space, before any alert.
    let [first, second] = &past[0].clone().batches(1)[..] else {
        anyhow::bail!("two events past the bound: {past:?}");
    };
    drop_past(db, first)?;
    assert_eq!(unalerted(&db.state()), std::slice::from_ref(&reached));
    mark_alerted(db, &reached.space);
    drop_past(db, second)?;
    assert_eq!(unalerted(&db.state()), []);

    // Once its events go, a space reaching the bound again is new.
    forget_reached(db, &reached.space);
    for _ in 0..KEPT + 1 {
        journaled(db, "busy", turn(), now)?;
    }
    let past = past_bound(db, KEPT)?;
    drop_past(db, &past[0])?;
    assert_eq!(unalerted(&db.state()), [reached]);
    Ok(())
}
