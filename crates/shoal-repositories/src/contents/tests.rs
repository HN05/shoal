use super::*;
use shoal_store::test_support::read_with;

#[test]
fn a_repository_has_spaces_while_one_names_it() -> Result<()> {
    let mut db = shoal_store::test_support::migrated()?;
    shoal_store::test_support::seeded(&mut db, |tx| {
        shoal_store::test_support::seeds::ready_workspace(tx, "repo", "work", "topic")
    })?;
    let read = read_with(&db, &[])?;
    assert!(!repository_has_spaces(&read, &"missing".into())?);
    assert!(repository_has_spaces(&read, &"repo".into())?);
    Ok(())
}
