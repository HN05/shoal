use shoal_protocol::model::Access;

use super::*;

fn access(space: &str, access: Access, hold: bool) -> SpaceAccess {
    SpaceAccess {
        space: SpaceId::from(space.to_owned()),
        access,
        hold,
    }
}

fn leaving() -> SpaceId {
    SpaceId::from("leaving".to_owned())
}

#[test]
fn a_worktree_goes_with_its_last_holder() {
    let alone = [access("leaving", Access::Write, true)];
    assert!(goes_without(&leaving(), &alone));
    let read_by_others = [
        access("leaving", Access::Write, true),
        access("reader", Access::Read, false),
        access("writer", Access::Write, false),
    ];
    assert!(goes_without(&leaving(), &read_by_others));
}

#[test]
fn a_worktree_another_space_holds_stays() {
    let held_by_a_reader = [
        access("leaving", Access::Write, true),
        access("keeper", Access::Read, true),
    ];
    assert!(!goes_without(&leaving(), &held_by_a_reader));
    let held_by_another_writer = [
        access("leaving", Access::Read, false),
        access("keeper", Access::Write, true),
    ];
    assert!(!goes_without(&leaving(), &held_by_another_writer));
}
