use super::*;

pub(super) fn accesses() -> Vec<StoredAccess> {
    let accesses = serde_json::json!([
        {"space_id": "work", "worktree_id": "work", "access": "write", "hold": {}},
        {"space_id": "chat", "worktree_id": "work", "access": "read"},
        {"space_id": "review", "worktree_id": "work", "access": "read", "hold": {"reason": "reviews it"}},
        {"space_id": SpaceId::ROOT, "worktree_id": "work", "access": "read", "hold": {"reason": "demo"}},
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
    grant(
        &tx,
        &holder.id,
        worktree,
        Access::Write,
        Some(WorktreeHold::default()),
    );
    grant(&tx, &reader.id, worktree, Access::Read, None);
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
    grant(&tx, &reader.id, worktree, Access::Read, None);
    grant(
        &tx,
        &holder.id,
        worktree,
        Access::Write,
        Some(WorktreeHold::default()),
    );
    crate::spaces::records::update_space(&tx, &worker.id, |row| row.worktree = None);
    end(&tx, &worker.id, worktree);

    let chosen = setting_up(&tx.state(), worktree, Some(&reader.id));

    assert_eq!(chosen, Some(holder.id.clone()));
}

#[test]
fn only_a_space_that_writes_the_worktree_it_works_in_writes_its_worktree() {
    use shoal_store::test_support::seeds;
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let [worker, reviewer] =
        ["worker", "reviewer"].map(|id| seeds::ready_workspace(&tx, "repo", id, id).unwrap());
    let worked = &worker.repository.worktree.id;
    grant(
        &tx,
        &worker.id,
        worked,
        Access::Write,
        Some(WorktreeHold::default()),
    );
    let reviewed = &reviewer.repository.worktree.id;
    grant(
        &tx,
        &reviewer.id,
        reviewed,
        Access::Read,
        Some(WorktreeHold::default()),
    );
    let chat = SpaceId::from("chat".to_owned());
    seeds::bare_space(&tx, &chat).unwrap();
    grant(
        &tx,
        &chat,
        &worker.repository.worktree.id,
        Access::Write,
        Some(WorktreeHold::default()),
    );

    let writing = writing_their_worktrees(&tx.state());

    assert_eq!(writing, [worker.id].into_iter().collect());
}
