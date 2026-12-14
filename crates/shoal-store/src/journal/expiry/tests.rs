use super::*;
use crate::journal::retention::record;
use crate::test_support::{migrated, seeds, write};
use std::path::Path;

fn removed(tx: &Write<'_>, id: &str) {
    record(
        tx,
        Deletion {
            space_id: id.into(),
            repository_id: None,
            removed_at: UnixTime::EPOCH,
        },
    );
}

#[test]
fn a_return_new_deletion_or_new_protection_invalidates_selected_work() -> Result<()> {
    let mut db = migrated()?;
    let tx = write(&mut db)?;
    let now = UnixTime::from_seconds(100);
    for id in ["back", "again", "filed", "restorable", "earlier"] {
        removed(&tx, id);
    }
    let state = Arc::new(tx.state());
    let selected: Vec<_> = candidates(&state, now)
        .filter_map(|candidate| candidate.expired(Duration::from_secs(100), now))
        .collect();
    assert_eq!(selected.len(), 5);
    seeds::bare_space(&tx, &"back".into())?;
    seeds::bare_space(&tx, &"again".into())?;
    seeds::forget_space(&tx, &"again".into())?;
    removed(&tx, "again");
    seeds::removed_files(&tx, &"filed".into(), UnixTime::MAX);
    seeds::removal_record(&tx, &"restorable".into(), None);
    for plan in selected {
        let at = if plan.id.as_str() == "earlier" {
            UnixTime::EPOCH
        } else {
            now
        };
        assert!(!plan.still_expired(&tx.state(), at), "{}", plan.id);
    }
    Ok(())
}

#[test]
fn pending_file_cleanup_keeps_the_deletion_until_the_last_file_goes() -> Result<()> {
    let mut db = migrated()?;
    let tx = write(&mut db)?;
    removed(&tx, "work");
    let id = "work".into();
    seeds::removed_files(&tx, &id, UnixTime::EPOCH);
    let file = seeds::space_file(&tx, &id, "note", Path::new("/note"))?;
    assert!(!eligible(&tx.state(), &id, UnixTime::EPOCH));
    seeds::forget_file(&tx, file);
    assert!(eligible(&tx.state(), &id, UnixTime::EPOCH));
    Ok(())
}
