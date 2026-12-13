use super::*;

/// Accesses as their records keep them: a space's own worktree, which it
/// writes and holds, and a space that reads it.
pub(super) fn accesses() -> Vec<StoredAccess> {
    let accesses = serde_json::json!([
        {"space_id": "work", "worktree_id": "work", "access": "write", "hold": true},
        {"space_id": "chat", "worktree_id": "work", "access": "read"},
    ]);
    serde_json::from_value(accesses).unwrap()
}

#[test]
fn a_removal_far_above_takes_every_space_below_it() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let [top, middle, first, second] = ["top", "middle", "first", "second"].map(|id| {
        shoal_store::test_support::seeds::ready_workspace(&tx, "repo", id, id)
            .unwrap()
            .id
    });
    shoal_store::test_support::seeds::parent(&tx, &middle, &top).unwrap();
    for child in [&first, &second] {
        shoal_store::test_support::seeds::parent(&tx, child, &middle).unwrap();
    }
    // The removal of `top` waits; no removal holds `middle` yet.
    let removing = |id: &SpaceId| *id == top;

    let mut taken = taken_with(&tx.state(), &first, removing, true);

    taken.sort();
    let mut expected = vec![top.clone(), middle, first, second];
    expected.sort();
    assert_eq!(taken, expected);
}
