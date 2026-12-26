use serde_json::json;

use super::*;
use crate::test_support::{migrated, put_kept, remove_kept};

/// Whether the store in `db` takes each change: a put of `jobs` "a", a put
/// of `jobs` "b", a removal of `jobs` "a" and a put of `notes` "a", after
/// a put of `jobs` "a" that precedes `refusal`.
fn taken(refusal: Refusal) -> anyhow::Result<[bool; 4]> {
    let db = migrated()?;
    put_kept(&db, "jobs", "a", None, &json!({}))?;
    refusal.impose(&db)?;
    Ok([
        put_kept(&db, "jobs", "a", None, &json!({})).is_ok(),
        put_kept(&db, "jobs", "b", None, &json!({})).is_ok(),
        remove_kept(&db, "jobs", "a").is_ok(),
        put_kept(&db, "notes", "a", None, &json!({})).is_ok(),
    ])
}

#[test]
fn a_refusal_refuses_only_its_changes_of_its_kinds() -> anyhow::Result<()> {
    let jobs = Refusal::of(&["jobs"], "disk full");
    let cases = [
        (Changes::All, [false, false, false, true]),
        (Changes::Puts, [false, false, true, true]),
        (Changes::Removals, [true, true, false, true]),
        (Changes::Replacements, [false, true, true, true]),
        (Changes::OfKey("b"), [true, false, true, true]),
    ];
    for (changes, expected) in cases {
        assert_eq!(taken(jobs.only(changes))?, expected, "{changes:?}");
    }
    Ok(())
}

#[test]
fn a_refused_change_fails_with_the_refusal_s_error_until_it_is_lifted() -> anyhow::Result<()> {
    let db = migrated()?;
    Refusal::of(&["jobs", "notes"], "the disk's full").impose(&db)?;
    let error = put_kept(&db, "notes", "a", None, &json!({})).unwrap_err();
    assert!(
        format!("{error:#}").contains("the disk's full"),
        "{error:#}"
    );
    lift(&db)?;
    put_kept(&db, "notes", "a", None, &json!({}))
}

#[test]
fn the_kinds_changed_after_a_sequence_name_each_kind_once() -> anyhow::Result<()> {
    let db = migrated()?;
    put_kept(&db, "earlier", "a", None, &json!({}))?;
    let after = crate::log::last_sequence(&db)?;
    put_kept(&db, "notes", "a", None, &json!({}))?;
    put_kept(&db, "jobs", "a", None, &json!({}))?;
    remove_kept(&db, "notes", "a")?;
    assert_eq!(kinds_changed_after(&db, after)?, ["jobs", "notes"]);
    Ok(())
}
