use rusqlite::Connection;
use shoal_protocol::state::QueueState;

use super::*;

/// A lifecycle over the test's own table, which allows only `queued` to
/// `starting`.
enum Entries {}

impl LifecycleColumn for Entries {
    type State = QueueState;
    type Id = &'static str;
    const TABLE: &'static str = "entries";
    const COLUMN: &'static str = "state";
    const KEY: &'static str = "id";
    const MOVES: &'static [(QueueState, QueueState)] =
        &[(QueueState::Queued, QueueState::Starting)];
}

/// A database whose `entries` table holds each of `rows`.
fn database(rows: &[(&str, QueueState)]) -> Connection {
    let db = crate::test_support::migrated().unwrap();
    db.execute(
        "CREATE TABLE entries(id TEXT PRIMARY KEY, state TEXT NOT NULL)",
        [],
    )
    .unwrap();
    for (id, state) in rows {
        (db.execute(
            "INSERT INTO entries VALUES (?1,?2)",
            rusqlite::params![id, state],
        ))
        .unwrap();
    }
    db
}

fn state(db: &Connection, id: &str) -> QueueState {
    db.query_row("SELECT state FROM entries WHERE id=?1", [id], |row| {
        row.get(0)
    })
    .unwrap()
}

#[test]
fn a_row_in_a_state_it_moves_from_moves_and_its_neighbour_stays() {
    let mut db = database(&[("a", QueueState::Queued), ("b", QueueState::Queued)]);
    let tx = crate::test_support::write_tables(&mut db).unwrap();
    let moved = transition::<Entries>(&tx, &"a", &[QueueState::Queued], QueueState::Starting);
    assert_eq!(moved.unwrap(), Transition::Moved);
    assert_eq!(state(&tx, "a"), QueueState::Starting);
    assert_eq!(state(&tx, "b"), QueueState::Queued);
}

#[test]
fn a_row_in_another_state_is_stale_with_that_state_and_keeps_it() {
    let mut db = database(&[("a", QueueState::Starting)]);
    let tx = crate::test_support::write_tables(&mut db).unwrap();
    let stale = transition::<Entries>(&tx, &"a", &[QueueState::Queued], QueueState::Starting);
    assert_eq!(stale.unwrap(), Transition::Stale(QueueState::Starting));
    let stale = transition::<Entries>(&tx, &"a", &[], QueueState::Starting);
    assert_eq!(stale.unwrap(), Transition::Stale(QueueState::Starting));
}

#[test]
fn a_key_no_row_has_is_gone() {
    let mut db = database(&[]);
    let tx = crate::test_support::write_tables(&mut db).unwrap();
    let gone = transition::<Entries>(&tx, &"a", &[QueueState::Queued], QueueState::Starting);
    assert_eq!(gone.unwrap(), Transition::Gone);
}

#[test]
fn a_move_the_declaration_lacks_is_refused_and_writes_nothing() {
    let mut db = database(&[("a", QueueState::Starting)]);
    let tx = crate::test_support::write_tables(&mut db).unwrap();
    let refused = transition::<Entries>(&tx, &"a", &[QueueState::Starting], QueueState::Queued);
    let error = refused.unwrap_err().to_string();
    assert!(
        error.contains("entries.state never moves from starting to queued"),
        "{error}"
    );
    assert_eq!(state(&tx, "a"), QueueState::Starting);
}

#[test]
fn a_row_may_stay_in_the_state_it_holds() {
    let mut db = database(&[("a", QueueState::Starting)]);
    let tx = crate::test_support::write_tables(&mut db).unwrap();
    let from = [QueueState::Queued, QueueState::Starting];
    let stayed = transition::<Entries>(&tx, &"a", &from, QueueState::Starting);
    assert_eq!(stayed.unwrap(), Transition::Moved);
    assert_eq!(state(&tx, "a"), QueueState::Starting);
}

#[test]
fn a_move_sets_the_columns_tied_to_its_state_in_its_own_statement() {
    let mut db = crate::test_support::migrated().unwrap();
    db.execute(
        "CREATE TABLE entries(id TEXT PRIMARY KEY, state TEXT NOT NULL, seen TEXT,
            CHECK((state='starting') = (seen IS NOT NULL)))",
        [],
    )
    .unwrap();
    db.execute("INSERT INTO entries VALUES ('a','queued',NULL)", [])
        .unwrap();
    let tx = crate::test_support::write_tables(&mut db).unwrap();
    let tied: [Tied<'_>; 1] = [("seen", &"now")];
    let moved = transition_with::<Entries>(
        &tx,
        &"a",
        &[QueueState::Queued],
        QueueState::Starting,
        &tied,
    );
    assert_eq!(moved.unwrap(), Transition::Moved);
    let seen: String = tx
        .query_row("SELECT seen FROM entries WHERE id='a'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        (state(&tx, "a"), seen.as_str()),
        (QueueState::Starting, "now")
    );
}

/// A lifecycle of the rows of `kinded` whose kind is `restart`.
enum Restarts {}

impl LifecycleColumn for Restarts {
    type State = QueueState;
    type Id = &'static str;
    const TABLE: &'static str = "kinded";
    const COLUMN: &'static str = "state";
    const KEY: &'static str = "id";
    const MOVES: &'static [(QueueState, QueueState)] =
        &[(QueueState::Queued, QueueState::Starting)];
    const KIND: Option<(&'static str, &'static str)> = Some(("kind", "restart"));
}

#[test]
fn a_lifecycle_of_one_kind_moves_its_rows_and_finds_another_kinds_gone() {
    let db = crate::test_support::migrated().unwrap();
    db.execute_batch(
        "CREATE TABLE kinded(id TEXT PRIMARY KEY, kind TEXT NOT NULL, state TEXT NOT NULL);
         INSERT INTO kinded VALUES ('r','restart','queued'), ('m','move','queued');",
    )
    .unwrap();
    let mut db = db;
    let tx = crate::test_support::write_tables(&mut db).unwrap();
    let from = [QueueState::Queued];
    let moved = transition::<Restarts>(&tx, &"r", &from, QueueState::Starting);
    assert_eq!(moved.unwrap(), Transition::Moved);
    let other = transition::<Restarts>(&tx, &"m", &from, QueueState::Starting);
    assert_eq!(other.unwrap(), Transition::Gone);
    let kept: String = (tx.query_row("SELECT state FROM kinded WHERE id='m'", [], |row| {
        row.get(0)
    }))
    .unwrap();
    assert_eq!(kept, "queued");
}
