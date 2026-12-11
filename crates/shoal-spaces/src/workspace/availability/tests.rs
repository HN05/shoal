use super::*;
use shoal_protocol::test_support;
use shoal_store::test_support::seeds;
use std::path::Path;

fn database() -> Result<rusqlite::Connection> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    shoal_store::test_support::seeded(&mut db, |tx| {
        seeds::ready_workspace(tx, "repo", "owner", "topic")?;
        seeds::repository(tx, &test_support::repository("other", Path::new("/other")))
    })?;
    Ok(db)
}

#[test]
fn a_branch_belongs_to_one_workspace_of_its_repository() -> Result<()> {
    let mut db = database()?;
    let tx = shoal_store::test_support::write(&mut db)?;
    let error =
        ensure_branch_available(&tx.state(), &"repo".into(), Some("topic"), None).unwrap_err();
    assert_eq!(Reason::of(&error), Some(Reason::NameTaken));
    ensure_branch_available(&tx.state(), &"other".into(), Some("topic"), None)?;
    ensure_branch_available(&tx.state(), &"repo".into(), Some("unused"), None)?;
    ensure_branch_available(&tx.state(), &"repo".into(), None, None)?;
    // A rename keeps its own branch.
    let owner = SpaceId::from("owner");
    ensure_branch_available(&tx.state(), &"repo".into(), Some("topic"), Some(&owner))?;
    Ok(())
}

#[test]
fn a_chosen_directory_name_belongs_to_one_workspace_of_any_repository() -> Result<()> {
    let db = database()?;
    let db = shoal_store::test_support::read_with(&db, crate::migrations::TESTED)?;
    // The owner's directory, `/work/owner`, has the name in another repository's directory too.
    let error = ensure_directory_free(db.state(), Path::new("/other/owner")).unwrap_err();
    assert!(
        error.to_string().contains("run the command again"),
        "{error:#}"
    );
    ensure_directory_free(db.state(), Path::new("/other/owner-2"))?;
    Ok(())
}
