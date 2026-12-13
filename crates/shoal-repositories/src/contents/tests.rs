use super::*;
use anyhow::Result;
use shoal_store::test_support;

#[test]
fn a_repository_has_spaces_while_one_names_it() -> Result<()> {
    let mut db = test_support::migrated()?;
    let tx = test_support::write(&mut db)?;
    let workspace = test_support::seeds::ready_workspace(&tx, "repo", "work", "topic")?;
    let state = tx.state();
    assert!(!repository_has_spaces(&state, &"missing".into()));
    assert!(repository_has_spaces(&state, workspace.repository_id()));
    assert_eq!(
        repository_spaces(&state, workspace.repository_id()),
        [workspace.id]
    );
    Ok(())
}
