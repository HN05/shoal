use shoal_forge::updates::{Edited, WatchRecord};
use shoal_ids::space_ids::SpaceId;

use super::*;

#[test]
fn shoals_own_change_reaches_a_cursor_that_names_the_item_in_other_letter_case()
-> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated()?;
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
