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

#[test]
fn a_worktree_is_set_up_by_the_caller_that_writes_it_else_its_worker_else_a_holder() {
    use shoal_store::test_support::seeds;
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let [worker, holder, reader] = ["worker", "holder", "reader"]
        .map(|id| seeds::ready_workspace(&tx, "repo", id, id).unwrap());
    let worktree = &worker.repository.worktree.id;
    grant(&tx, &holder.id, worktree, Access::Write, true);
    grant(&tx, &reader.id, worktree, Access::Read, false);
    let state = tx.state();
    let set_up_by = |preferred: Option<&SpaceId>| setting_up(&state, worktree, preferred);

    let chosen = [
        set_up_by(Some(&holder.id)),
        set_up_by(Some(&reader.id)),
        set_up_by(None),
    ];

    let (worker, holder) = (Some(worker.id.clone()), Some(holder.id.clone()));
    assert_eq!(chosen, [holder, worker.clone(), worker]);
}

#[test]
fn a_worktree_whose_worker_is_gone_is_set_up_by_a_holder_rather_than_a_reader() {
    use shoal_store::test_support::seeds;
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let [worker, holder, reader] = ["worker", "holder", "reader"]
        .map(|id| seeds::ready_workspace(&tx, "repo", id, id).unwrap());
    let worktree = &worker.repository.worktree.id;
    grant(&tx, &reader.id, worktree, Access::Read, false);
    grant(&tx, &holder.id, worktree, Access::Write, true);
    crate::spaces::records::update_space(&tx, &worker.id, |row| row.worktree = None);
    end(&tx, &worker.id, worktree);

    let chosen = setting_up(&tx.state(), worktree, Some(&reader.id));

    assert_eq!(chosen, Some(holder.id.clone()));
}
