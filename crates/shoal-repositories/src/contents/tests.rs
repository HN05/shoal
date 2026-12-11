use super::*;
use shoal_store::test_support::{queries::populated_database, read_with};

#[test]
fn a_repository_has_spaces_while_one_names_it() -> Result<()> {
    let db = populated_database()?;
    let read = read_with(&db, &[])?;
    assert!(!repository_has_spaces(&read, &"missing".into())?);
    assert!(repository_has_spaces(&read, &"owner-0".into())?);
    Ok(())
}
