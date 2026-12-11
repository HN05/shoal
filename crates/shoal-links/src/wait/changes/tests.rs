use shoal_forge::updates::{Edited, WatchRecord};
use shoal_ids::space_ids::SpaceId;
use shoal_store::test_support::migrated_with;

use super::*;

mod reported;

#[test]
fn shoals_own_change_reaches_a_cursor_that_names_the_item_in_other_letter_case()
-> anyhow::Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let (id, linked) = (
        SpaceId::from("work"),
        "https://github.com/Team/App/issues/42",
    );
    save_cursor_record(db, &id, linked, &WatchRecord::default())?;
    let before = serde_json::to_value(cursor_record(&db.state(), &id, linked).unwrap())?;
    let edited = Edited::dependency("https://github.com/team/app/issues/12", true);
    record_shoal_change(db, "https://github.com/team/app/issues/42", &edited)?;
    let after = serde_json::to_value(cursor_record(&db.state(), &id, linked).unwrap())?;
    assert_ne!(before, after, "the cursor took no own change");
    Ok(())
}

#[test]
fn shoals_own_change_reaches_a_cursor_that_names_the_item_by_another_scheme() -> anyhow::Result<()>
{
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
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
        Ok(serde_json::to_value(
            cursor_record(&db.state(), id, url).unwrap(),
        )?)
    };
    let (before, unrelated) = (read(&id, linked)?, read(&other.0, other.1)?);
    let edited = Edited::dependency("https://forge.example/team/app/issues/12", true);
    record_shoal_change(db, "https://forge.example/team/app/issues/42", &edited)?;
    assert_ne!(before, read(&id, linked)?, "the cursor took no own change");
    assert_eq!(unrelated, read(&other.0, other.1)?);
    Ok(())
}

#[test]
fn a_queued_update_wakes_the_watches() -> anyhow::Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let follow_ups = queue_update(db, &SpaceId::from("work"), update("queued"))?;
    assert_eq!(follow_ups, FollowUps::wake(Wake::ItemUpdates));
    Ok(())
}

#[test]
fn acknowledged_deliveries_wake_the_waits_for_an_idle_agents_updates() -> anyhow::Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = SpaceId::from("work");
    drop(queue_update(db, &id, update("delivered"))?);
    let follow_ups = acknowledge_deliveries(db, &[id], &["delivered".to_owned()])?;
    assert_eq!(follow_ups, FollowUps::wake(Wake::Agents));
    Ok(())
}

/// A merge conflict of the branch `fix`, delivered as `delivery`.
fn update(delivery: &str) -> Update {
    Update {
        url: "fix".into(),
        kind: shoal_forge_types::updates::UpdateKind::MergeConflict,
        message: "fix conflicts with main".into(),
        delivery: delivery.into(),
        check: None,
        workspace: None,
    }
}
