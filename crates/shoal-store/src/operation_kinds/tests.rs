use anyhow::Result;
use rusqlite::Connection;
use serde_json::json;
use shoal_protocol::state::QueueState;

use super::*;
use crate::test_kinds::{Host, HostOperations, HostWriter, QueuedHosts, SCHEMAS};
use crate::test_support::{migrated_with, write_with};

/// A database with the tests' kinds and two hosts.
fn database() -> Result<Connection> {
    let mut db = migrated_with(SCHEMAS)?;
    let tx = write_with(&mut db, SCHEMAS)?;
    for id in ["a", "b"] {
        tx.put(&HostWriter, Host { id: id.into() });
    }
    tx.commit()?;
    Ok(db)
}

fn started(tx: &Write<'_>, host: &str, kind: QueueState) -> OperationId {
    let record = json!({ "host": host });
    HostOperations::start(tx, &host.to_owned(), kind, QueueState::Queued, record)
}

#[test]
fn an_operation_reads_back_as_started_among_its_subjects_and_kinds() -> Result<()> {
    let mut db = database()?;
    let tx = write_with(&mut db, SCHEMAS)?;
    let first = started(&tx, "a", QueueState::Queued);
    let second = started(&tx, "b", QueueState::Queued);
    let third = started(&tx, "a", QueueState::Starting);
    let state = tx.state();
    let ids = |operations: Vec<&<HostOperations as Kind>::Record>| -> Vec<OperationId> {
        operations.iter().map(|operation| operation.id).collect()
    };
    assert_eq!(
        ids(of_subject::<HostOperations>(&state, &"a".into())),
        [first, third]
    );
    assert_eq!(
        ids(of_kind::<HostOperations>(&state, QueueState::Queued)),
        [first, second]
    );
    let read = get::<HostOperations>(&state, first).unwrap();
    assert_eq!(read.record, json!({ "host": "a" }));
    assert_eq!(read.state::<QueueState>()?, QueueState::Queued);
    assert!(!read.claimed());
    assert!(exists::<HostOperations>(
        &state,
        &"a".into(),
        QueueState::Starting
    ));
    assert!(!exists::<HostOperations>(
        &state,
        &"b".into(),
        QueueState::Starting
    ));
    Ok(())
}

#[test]
fn an_id_is_never_given_again_once_its_operation_finished() -> Result<()> {
    let mut db = database()?;
    let tx = write_with(&mut db, SCHEMAS)?;
    let first = started(&tx, "a", QueueState::Queued);
    HostOperations::finish(&tx, first);
    let second = started(&tx, "a", QueueState::Queued);
    assert!(second > first, "{second} follows {first}");
    assert!(get::<HostOperations>(&tx.state(), first).is_none());
    Ok(())
}

#[test]
fn a_released_claim_leaves_the_operation_unclaimed() -> Result<()> {
    let mut db = database()?;
    let tx = write_with(&mut db, SCHEMAS)?;
    let id = started(&tx, "a", QueueState::Queued);
    let claim = crate::claims::ClaimId::new(7);
    crate::test_support::seeds::claim(
        &tx,
        crate::claims::StoredClaim {
            id: claim,
            kind: crate::claims::ClaimKind::OperationStep,
            mode: crate::claims::ClaimMode::Exclusive,
            subjects: vec!["a".into()],
            daemon_run: "run".into(),
        },
    );
    HostOperations::claim(&tx, id, 7)?;
    tx.commit()?;
    let tx = write_with(&mut db, SCHEMAS)?;
    assert!(get::<HostOperations>(&tx.state(), id).unwrap().claimed());
    crate::test_support::seeds::release_claim(&tx, claim);
    tx.commit()?;
    let tx = write_with(&mut db, SCHEMAS)?;
    assert!(!get::<HostOperations>(&tx.state(), id).unwrap().claimed());
    Ok(())
}

#[test]
fn a_rewritten_record_reads_back_and_an_operation_goes_with_its_subject() -> Result<()> {
    let mut db = database()?;
    let tx = write_with(&mut db, SCHEMAS)?;
    let id = started(&tx, "a", QueueState::Queued);
    HostOperations::rewrite(&tx, id, json!({ "held": true }))?;
    let state = tx.state();
    assert_eq!(
        get::<HostOperations>(&state, id).unwrap().record,
        json!({ "held": true })
    );
    tx.commit()?;
    let tx = write_with(&mut db, SCHEMAS)?;
    tx.remove(&HostWriter, &Key::new("a"));
    tx.commit()?;
    let tx = write_with(&mut db, SCHEMAS)?;
    assert!(all::<HostOperations>(&tx.state()).is_empty());
    Ok(())
}

#[test]
fn a_transition_moves_only_as_declared_and_from_the_states_it_names() -> Result<()> {
    let mut db = database()?;
    let tx = write_with(&mut db, SCHEMAS)?;
    let id = started(&tx, "a", QueueState::Queued);
    let other = started(&tx, "a", QueueState::Starting);
    let undeclared = QueuedHosts::transition(&tx, &id, &[QueueState::Queued], QueueState::Failed);
    let error = format!("{:#}", undeclared.unwrap_err());
    assert!(
        error.contains("never move from queued to failed"),
        "{error}"
    );
    let stale = QueuedHosts::transition(&tx, &id, &[QueueState::Starting], QueueState::Failed)?;
    assert_eq!(stale, Transition::Stale(QueueState::Queued));
    let moved = QueuedHosts::transition(&tx, &id, &[QueueState::Queued], QueueState::Starting)?;
    assert_eq!(moved, Transition::Moved);
    let read = get::<HostOperations>(&tx.state(), id)
        .unwrap()
        .state::<QueueState>()?;
    assert_eq!(read, QueueState::Starting);
    let of_another_kind =
        QueuedHosts::transition(&tx, &other, &[QueueState::Queued], QueueState::Starting)?;
    assert_eq!(of_another_kind, Transition::Gone);
    Ok(())
}
