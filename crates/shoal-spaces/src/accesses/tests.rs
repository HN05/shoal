use proptest::{collection::vec, prelude::*, test_runner::TestRunner};
use shoal_core::test_support::properties::config;
use shoal_protocol::model::Access;

use super::*;

fn access(space: &str, access: Access, hold: bool) -> SpaceAccess {
    SpaceAccess {
        space: SpaceId::from(space.to_owned()),
        access,
        hold,
    }
}

fn ids(names: &[&str]) -> Vec<SpaceId> {
    names
        .iter()
        .map(|name| SpaceId::from((*name).to_owned()))
        .collect()
}

fn home(worker: Option<&SpaceId>) -> (WorktreeCopy, Option<&SpaceId>) {
    (WorktreeCopy::Home, worker)
}

fn replica() -> (WorktreeCopy, Option<&'static SpaceId>) {
    (WorktreeCopy::Replica, None)
}

fn goes(with: &str) -> Option<Fate> {
    Some(Fate::Goes {
        with: SpaceId::from(with.to_owned()),
    })
}

#[test]
fn a_worktree_no_other_space_holds_goes_with_its_worker() {
    let taken = ids(&["work"]);
    let accessors = [
        access("work", Access::Write, true),
        access("reader", Access::Read, false),
    ];
    let worker = SpaceId::from("work".to_owned());
    assert_eq!(
        fate(home(Some(&worker)), &accessors, &Taken(&taken)),
        goes("work")
    );
}

#[test]
fn a_worktree_another_space_holds_stays_when_its_worker_goes() {
    let taken = ids(&["work"]);
    let accessors = [
        access("work", Access::Write, true),
        access("keeper", Access::Read, true),
    ];
    let worker = SpaceId::from("work".to_owned());
    assert_eq!(
        fate(home(Some(&worker)), &accessors, &Taken(&taken)),
        Some(Fate::Stays)
    );
}

#[test]
fn a_worktree_whose_worker_left_goes_with_its_first_holder_nearest_the_root() {
    let taken = ids(&["parent", "child"]);
    let accessors = [
        access("child", Access::Write, true),
        access("parent", Access::Read, true),
    ];
    assert_eq!(fate(home(None), &accessors, &Taken(&taken)), goes("parent"));
}

#[test]
fn a_worktree_a_space_the_removal_leaves_works_in_stays() {
    let taken = ids(&["reader"]);
    let accessors = [
        access("work", Access::Write, false),
        access("reader", Access::Read, true),
    ];
    let worker = SpaceId::from("work".to_owned());
    assert_eq!(
        fate(home(Some(&worker)), &accessors, &Taken(&taken)),
        Some(Fate::Stays)
    );
}

#[test]
fn a_removal_that_takes_no_space_with_access_leaves_the_worktree_alone() {
    let taken = ids(&["other"]);
    let accessors = [access("work", Access::Write, true)];
    let worker = SpaceId::from("work".to_owned());
    assert_eq!(fate(home(Some(&worker)), &accessors, &Taken(&taken)), None);
}

#[test]
fn a_replica_stays_while_a_space_the_removal_leaves_reads_it() {
    let taken = ids(&["reader"]);
    let accessors = [
        access("reader", Access::Read, false),
        access("other", Access::Read, false),
    ];
    assert_eq!(
        fate(replica(), &accessors, &Taken(&taken)),
        Some(Fate::Stays)
    );
}

#[test]
fn a_replica_goes_with_the_last_space_with_access_though_it_holds_nothing() {
    let taken = ids(&["reader"]);
    let accessors = [access("reader", Access::Read, false)];
    assert_eq!(fate(replica(), &accessors, &Taken(&taken)), goes("reader"));
}

#[test]
fn a_replica_stays_while_a_writer_without_a_hold_the_removal_leaves_has_access() {
    let taken = ids(&["reader"]);
    let accessors = [
        access("reader", Access::Read, false),
        access("writer", Access::Write, false),
    ];
    assert_eq!(
        fate(replica(), &accessors, &Taken(&taken)),
        Some(Fate::Stays)
    );
    let taken = ids(&["writer"]);
    let accessors = [access("writer", Access::Write, false)];
    assert_eq!(fate(replica(), &accessors, &Taken(&taken)), goes("writer"));
}

#[test]
fn a_home_that_only_a_reader_keeps_goes_with_it_as_before() {
    let taken = ids(&["reader"]);
    let accessors = [
        access("reader", Access::Read, false),
        access("other", Access::Read, false),
    ];
    assert_eq!(fate(home(None), &accessors, &Taken(&taken)), goes("reader"));
}

fn accessor() -> impl Strategy<Value = SpaceAccess> {
    let access = prop_oneof![Just(Access::Read), Just(Access::Write)];
    (0..5u8, access, any::<bool>()).prop_map(|(space, access, hold)| SpaceAccess {
        space: SpaceId::from(format!("s{space}")),
        access,
        hold,
    })
}

fn case() -> impl Strategy<Value = (Option<SpaceId>, Vec<SpaceAccess>, Vec<SpaceId>)> {
    let space = (0..5u8).prop_map(|space| SpaceId::from(format!("s{space}")));
    (
        proptest::option::of(space.clone()),
        vec(accessor(), 0..5),
        vec(space, 0..4),
    )
}

#[test]
fn a_worktree_held_outside_the_removal_never_goes() {
    TestRunner::new(config())
        .run(&case(), |(worker, accessors, taken)| {
            let held_outside =
                (accessors.iter()).any(|access| access.hold && !taken.contains(&access.space));
            let fate = fate(home(worker.as_ref()), &accessors, &Taken(&taken));
            let goes = matches!(fate, Some(Fate::Goes { .. }));
            prop_assert!(!held_outside || !goes, "{fate:?}");
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_worktree_that_goes_goes_with_a_space_the_removal_takes() {
    TestRunner::new(config())
        .run(&case(), |(worker, accessors, taken)| {
            if let Some(Fate::Goes { with }) =
                fate(home(worker.as_ref()), &accessors, &Taken(&taken))
            {
                prop_assert!(taken.contains(&with), "{with}");
                let worker_taken = worker.as_ref().is_some_and(|worker| taken.contains(worker));
                prop_assert!(!worker_taken || worker.as_ref() == Some(&with), "{with}");
            }
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_removal_that_touches_the_worktree_decides_its_fate() {
    TestRunner::new(config())
        .run(&case(), |(worker, accessors, taken)| {
            let touched = (accessors.iter()).any(|access| taken.contains(&access.space))
                || worker.as_ref().is_some_and(|worker| taken.contains(worker));
            let fate = fate(home(worker.as_ref()), &accessors, &Taken(&taken));
            prop_assert_eq!(touched, fate.is_some(), "{:?}", fate);
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_replica_with_access_outside_the_removal_never_goes() {
    TestRunner::new(config())
        .run(
            &(vec(accessor(), 0..5), vec(accessor(), 0..4)),
            |(accessors, taken)| {
                let taken: Vec<SpaceId> = taken.into_iter().map(|access| access.space).collect();
                let read_outside = (accessors.iter()).any(|access| !taken.contains(&access.space));
                let fate = fate(replica(), &accessors, &Taken(&taken));
                let goes = matches!(fate, Some(Fate::Goes { .. }));
                prop_assert!(!read_outside || !goes, "{fate:?}");
                Ok(())
            },
        )
        .unwrap();
}
