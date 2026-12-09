use super::*;
use crate::removal::UnsavedWork;
use crate::transfer::{Carrying, MoveDestination, SshDestination};
use shoal_ids::move_tickets::MoveTicket;
use shoal_protocol::test_support;
use shoal_store::test_support::seeds;
use std::path::Path;

/// A move of the chat `chat` over SSH, recorded in `phase`.
fn recorded(tx: &Write<'_>, phase: MovePhase) -> Result<MoveRecord> {
    seeds::chat(
        tx,
        &test_support::chat("chat", None, "chat", Path::new("/root")),
    )?;
    let record = MoveRecord {
        phase,
        ..ssh_move()
    };
    insert(tx, &record)?;
    Ok(record)
}

/// Record a move of the space `space` to a file, which takes only that
/// space, in its first phase.
pub(crate) fn moving(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    let record = MoveRecord {
        space: space.clone(),
        destination: MoveDestination::File {
            path: "/moving.shoal".into(),
        },
        ticket: MoveTicket::generate(),
        carrying: Carrying::Subtree,
        unsaved: UnsavedWork::All,
        phase: MovePhase::Packing,
        checkpoints: Default::default(),
        saved_before: Default::default(),
    };
    insert(tx, &record)
}

fn phase(tx: &Write<'_>) -> Result<Option<MovePhase>> {
    Ok(read(&tx.state(), &"chat".into())?.map(|record| record.phase))
}

/// Moves as their operations keep them, which take every part of their
/// shape.
pub(crate) fn samples() -> Vec<StoredMove> {
    serde_json::from_value(serde_json::json!([
        {"destination": {"kind": "ssh", "host": "far", "shoal": "/opt/shoal/bin/shoal",
            "resume": true},
            "ticket": "ticket-0", "carrying": "subtree",
            "unsaved": {"confirmed": {"files": true, "detached_head": "a".repeat(40),
                "files_restorable": true, "children": ["child"]}},
            "checkpoints": {"work": 3}, "saved_before": {"work": ["run-1"]}},
        {"destination": {"kind": "machine", "machine": "laptop", "member": "machine-1", "resume": false},
            "ticket": "ticket-1", "carrying": {"selected": ["child", "grandchild"]},
            "unsaved": {"confirmed": {"files": false, "detached_head": null,
                "files_restorable": false}}},
        {"destination": {"kind": "held"}, "ticket": "ticket-2", "carrying": "subtree",
            "unsaved": "all", "held_until": 1800000000, "after_turn": true},
        {"destination": {"kind": "file", "path": "/backups/space.shoal"},
            "ticket": "ticket-3", "carrying": "subtree", "unsaved": "all"},
        {"destination": {"kind": "directory", "path": "/backups"},
            "ticket": "ticket-4", "carrying": "subtree", "unsaved": "all"},
        {"destination": {"kind": "client", "path": "/tmp/space.shoal"},
            "ticket": "ticket-5", "carrying": "subtree", "unsaved": "all"},
        {"destination": {"kind": "ssh", "host": "user@near", "resume": false},
            "ticket": "ticket-6", "carrying": "subtree", "unsaved": "all"},
    ]))
    .unwrap()
}

/// Moves that wait for their agent's turn as their operations keep them,
/// as the orders they wait to run.
pub(crate) fn waiting() -> Vec<WaitingMove> {
    serde_json::from_value(serde_json::json!([
        {"order": {"spaces": ["work"], "recursive": true, "keep": true, "checkpoint": 3,
            "consent": "any", "check_only": true,
            "destination": {"kind": "machine", "machine": "laptop", "resume": true}},
            "worker": "operation-1"},
        {"order": {"spaces": ["work"], "recursive": false,
            "consent": {"answered": "Move chat planner to machine desk"},
            "destination": {"kind": "machine", "machine": "desk", "resume": false}}},
        {"order": {"spaces": ["planner"], "recursive": false,
            "destination": {"kind": "machine", "machine": "desk", "resume": true}}},
    ]))
    .unwrap()
}

#[test]
fn a_move_round_trips_through_its_operation() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let record = recorded(&tx, MovePhase::Packing)?;
    let state = tx.state();
    let [operation] = (shoal_store::operation_kinds::of_subject::<
        crate::space_operations::SpaceOperations,
    >(&state, &"chat".into()))
    .try_into()
    .unwrap();
    let phase: MovePhase = operation.state()?;
    assert_eq!(
        (operation.kind, phase),
        (SpaceOperationKind::Move, MovePhase::Packing)
    );
    assert_eq!(read(&tx.state(), &record.space)?, Some(record));
    Ok(())
}

#[test]
fn packing_refuses_a_move_its_destination_took_meanwhile() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let mut record = recorded(&tx, MovePhase::Packing)?;
    delivered(&tx, &record.space, &record.ticket)?;
    record.phase = MovePhase::Delivering;
    let error = packed(&tx, &record).unwrap_err();
    assert!(error.to_string().contains("delivered"), "{error:#}");
    assert_eq!(phase(&tx)?, Some(MovePhase::Delivered));
    Ok(())
}

#[test]
fn a_delivered_move_is_not_returned_to_packing() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let record = recorded(&tx, MovePhase::Delivered)?;
    let error = unread(&tx, &record.space, &record.ticket).unwrap_err();
    assert!(error.to_string().contains("delivered"), "{error:#}");
    assert_eq!(phase(&tx)?, Some(MovePhase::Delivered));
    Ok(())
}

#[test]
fn delivering_again_accepts_a_move_already_delivered() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let record = recorded(&tx, MovePhase::Delivered)?;
    delivered(&tx, &record.space, &record.ticket)?;
    assert_eq!(phase(&tx)?, Some(MovePhase::Delivered));
    Ok(())
}

#[test]
fn a_whole_read_of_a_delivered_move_keeps_it_delivered() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let record = recorded(&tx, MovePhase::Delivered)?;
    read_whole(&tx, &record.space, &record.ticket, UnixTime::now())?;
    assert_eq!(phase(&tx)?, Some(MovePhase::Delivered));
    Ok(())
}

#[test]
fn a_move_that_ended_is_not_recorded_again() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let record = recorded(&tx, MovePhase::Delivering)?;
    forget(&tx, &record.space, &record.ticket)?;
    read_whole(&tx, &record.space, &record.ticket, UnixTime::now())?;
    let error = delivered(&tx, &record.space, &record.ticket).unwrap_err();
    assert!(error.to_string().contains("ended"), "{error:#}");
    assert_eq!(phase(&tx)?, None);
    Ok(())
}

fn ssh_move() -> MoveRecord {
    MoveRecord {
        space: "chat".into(),
        destination: MoveDestination::Ssh(SshDestination {
            host: "far".into(),
            shoal: None,
            resume: true,
        }),
        ticket: MoveTicket::generate(),
        carrying: Carrying::Subtree,
        unsaved: UnsavedWork::All,
        phase: MovePhase::Packing,
        checkpoints: Default::default(),
        saved_before: Default::default(),
    }
}

#[test]
fn a_move_takes_its_space_and_those_it_saved_work_of_until_forgotten() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    for name in ["top", "below", "beside"] {
        seeds::chat(
            &tx,
            &test_support::chat(name, None, name, Path::new("/root")),
        )?;
    }
    let record = MoveRecord {
        space: "top".into(),
        destination: MoveDestination::File {
            path: "/moving.shoal".into(),
        },
        ticket: MoveTicket::generate(),
        carrying: Carrying::Subtree,
        unsaved: UnsavedWork::All,
        phase: MovePhase::Packing,
        checkpoints: Default::default(),
        saved_before: [("below".into(), Default::default())].into(),
    };
    let moving = |tx: &Write<'_>| -> Result<Vec<bool>> {
        (["top", "below", "beside"].into_iter())
            .map(|id| Ok(taken::moving(&tx.state(), &id.into())))
            .collect()
    };

    insert(&tx, &record)?;
    assert_eq!(moving(&tx)?, [true, true, false]);
    forget(&tx, &record.space, &record.ticket)?;
    assert_eq!(moving(&tx)?, [false, false, false]);
    Ok(())
}

#[test]
fn forgetting_an_earlier_move_leaves_a_later_one_of_the_space() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let record = recorded(&tx, MovePhase::Packing)?;

    let earlier = MoveTicket::generate();
    assert_eq!(forget(&tx, &record.space, &earlier)?, Forgotten::Replaced);
    assert_eq!(read(&tx.state(), &record.space)?, Some(record.clone()));
    let ended = Forgotten::Ended { after_turn: false };
    assert_eq!(forget(&tx, &record.space, &record.ticket)?, ended);
    // Once it is forgotten, as once the space ended with it.
    assert_eq!(
        forget(&tx, &record.space, &record.ticket)?,
        Forgotten::Absent
    );
    Ok(())
}

#[test]
fn an_earlier_move_never_delivers_a_later_one_of_the_space() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let record = recorded(&tx, MovePhase::Delivering)?;

    let error = delivered(&tx, &record.space, &MoveTicket::generate()).unwrap_err();
    assert!(error.to_string().contains("ended"), "{error:#}");
    assert_eq!(phase(&tx)?, Some(MovePhase::Delivering));
    Ok(())
}
