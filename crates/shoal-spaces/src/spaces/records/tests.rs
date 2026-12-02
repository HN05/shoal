use shoal_store::test_support::{migrated_with, seeds, write};

use super::*;
use crate::config::permissions::Acting;

#[test]
fn a_recorded_mode_replaces_the_space_s_mode_and_narrowing() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let id = seeds::ready_workspace(&db, "repo", "work", "fix")
        .unwrap()
        .id;
    let tx = write(&mut db).unwrap();
    let narrowing = PermissionsConfig {
        admin: Some(Acting::Deny),
        ..Default::default()
    };
    record_mode(&tx, &id, &ModeName::from("review"), &narrowing).unwrap();
    let (mode, recorded): (Option<ModeName>, PermissionsConfig) = tx
        .query_row(
            "SELECT record,narrowing FROM spaces WHERE id=?1",
            [&id],
            |row| {
                let mode = shoal_store::space_records::stored(row, "record")?.mode;
                Ok((mode, store::narrowing(row, "narrowing")?))
            },
        )
        .unwrap();
    assert_eq!(
        (mode.as_ref().map(AsRef::as_ref), recorded),
        (Some("review"), narrowing)
    );
}

#[test]
fn a_renumbered_space_takes_its_new_number() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let id = seeds::ready_workspace(&db, "repo", "work", "fix")
        .unwrap()
        .id;
    let tx = write(&mut db).unwrap();
    renumber(&tx, &id, SpaceNumber::new(42)).unwrap();
    let number: SpaceNumber = tx
        .query_row("SELECT number FROM spaces WHERE id=?1", [&id], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(number, SpaceNumber::new(42));
}
