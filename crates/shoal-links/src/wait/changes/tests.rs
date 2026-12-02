use shoal_forge::updates::{Edited, WatchRecord};
use shoal_ids::space_ids::SpaceId;
use shoal_store::test_support::migrated_with;

use super::*;

#[test]
fn shoals_own_change_reaches_a_cursor_that_names_the_item_in_other_letter_case()
-> anyhow::Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let (id, linked) = (
        SpaceId::from("work"),
        "https://github.com/Team/App/issues/42",
    );
    save_cursor_record(db, &id, linked, &WatchRecord::default())?;
    let before = serde_json::to_value(cursor_record(db, &id, linked)?.unwrap())?;
    let edited = Edited::dependency("https://github.com/team/app/issues/12", true);
    record_shoal_change(db, "https://github.com/team/app/issues/42", &edited)?;
    let after = serde_json::to_value(cursor_record(db, &id, linked)?.unwrap())?;
    assert_ne!(before, after, "the cursor took no own change");
    Ok(())
}

#[test]
fn shoals_own_change_reaches_a_cursor_that_names_the_item_by_another_scheme() -> anyhow::Result<()>
{
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let (id, linked) = (
        SpaceId::from("work"),
        "http://forge.example/team/app/issues/42",
    );
    let other = (
        SpaceId::from("other"),
        "http://forge.example/team/app/issues/420",
    );
    save_cursor_record(db, &id, linked, &WatchRecord::default())?;
    save_cursor_record(db, &other.0, other.1, &WatchRecord::default())?;
    let read = |id: &SpaceId, url: &str| -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::to_value(cursor_record(db, id, url)?.unwrap())?)
    };
    let (before, unrelated) = (read(&id, linked)?, read(&other.0, other.1)?);
    let edited = Edited::dependency("https://forge.example/team/app/issues/12", true);
    record_shoal_change(db, "https://forge.example/team/app/issues/42", &edited)?;
    assert_ne!(before, read(&id, linked)?, "the cursor took no own change");
    assert_eq!(unrelated, read(&other.0, other.1)?);
    Ok(())
}
