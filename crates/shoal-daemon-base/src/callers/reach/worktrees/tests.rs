use shoal_protocol::config::permissions::Acting;

use super::super::Stance;
use super::*;

/// A scoped caller's stances, with the given value of each key.
fn scoped(read: Acting, control: Acting) -> Stances {
    let stance = |key| Stance {
        every_space: false,
        key,
    };
    Stances {
        read: stance(read),
        control: stance(control),
    }
}

/// A caller of the default modes: it reads every space and controls only
/// its subtree.
fn agent() -> Stances {
    scoped(Acting::Direct, Acting::Deny)
}

/// A caller that keeps both questions to its subtree, as the system mode
/// does.
fn confined() -> Stances {
    scoped(Acting::Deny, Acting::Deny)
}

/// A caller that asks approval for whatever lies outside its subtree.
fn asking() -> Stances {
    scoped(Acting::Propose, Acting::Propose)
}

fn root() -> Stances {
    let mut stances = confined();
    stances.read.every_space = true;
    stances.control.every_space = true;
    stances
}

fn own() -> Placement {
    Placement {
        own_subtree: true,
        ..Placement::default()
    }
}

fn outside() -> Placement {
    Placement::default()
}

fn space(id: &str) -> SpaceId {
    SpaceId::from(id.to_owned())
}

fn accessor(id: &str, access: Access, hold: bool, placement: Placement) -> Accessor {
    Accessor {
        space: space(id),
        access,
        hold,
        placement,
    }
}

/// The worktree `w`, with `accessors`, which no approval takes.
fn worktree(accessors: Vec<Accessor>) -> AccessedWorktree {
    AccessedWorktree {
        id: WorktreeId::from("w".to_owned()),
        accessors,
        granted: Placement::default(),
    }
}

/// A worktree the space `owner`, lying at `placement`, writes and holds.
fn held_by(owner: &str, placement: Placement) -> AccessedWorktree {
    worktree(vec![accessor(owner, Access::Write, true, placement)])
}

fn asked_for_worktree(question: Question) -> Decision {
    Decision::Ask(vec![Asking {
        question,
        reached: WorktreeId::from("w".to_owned()).into(),
    }])
}

#[test]
fn a_caller_reads_a_worktree_any_space_it_reads_has_access_to() {
    let read_inside = worktree(vec![
        accessor("other", Access::Write, true, outside()),
        accessor("mine", Access::Read, false, own()),
    ]);
    assert_eq!(confined().reads_worktree(&read_inside), Decision::Yes);
    let outside_only = held_by("other", outside());
    assert_eq!(
        confined().reads_worktree(&outside_only),
        Decision::No(PermissionKey::ReadAnySpace)
    );
    assert_eq!(agent().reads_worktree(&outside_only), Decision::Yes);
    assert_eq!(
        asking().reads_worktree(&outside_only),
        asked_for_worktree(Question::Read)
    );
}

#[test]
fn only_a_writer_the_caller_controls_lets_it_control_the_worktree() {
    let read_inside = worktree(vec![
        accessor("other", Access::Write, true, outside()),
        accessor("mine", Access::Read, true, own()),
    ]);
    // Its own space only reads the worktree, even holding it.
    assert_eq!(
        agent().controls_worktree(&read_inside),
        Decision::No(PermissionKey::ControlAnySpace)
    );
    assert_eq!(
        agent().controls_worktree(&held_by("mine", own())),
        Decision::Yes
    );
    assert_eq!(
        asking().controls_worktree(&read_inside),
        asked_for_worktree(Question::Control)
    );
    assert_eq!(root().controls_worktree(&read_inside), Decision::Yes);
}

#[test]
fn an_approval_of_the_worktree_itself_takes_it() {
    let mut granted = held_by("other", outside());
    granted.granted.read_granted = true;
    assert_eq!(confined().reads_worktree(&granted), Decision::Yes);
    assert_eq!(
        confined().controls_worktree(&granted),
        Decision::No(PermissionKey::ControlAnySpace)
    );
    granted.granted.control_granted = true;
    assert_eq!(confined().controls_worktree(&granted), Decision::Yes);
}

#[test]
fn a_worktree_no_space_has_access_to_lies_outside_every_subtree() {
    let orphan = worktree(Vec::new());
    assert_eq!(
        confined().reads_worktree(&orphan),
        Decision::No(PermissionKey::ReadAnySpace)
    );
    assert_eq!(agent().reads_worktree(&orphan), Decision::Yes);
    assert_eq!(
        agent().controls_worktree(&orphan),
        Decision::No(PermissionKey::ControlAnySpace)
    );
    assert_eq!(root().controls_worktree(&orphan), Decision::Yes);
}

fn giving(to: &str, placement: Placement, access: Access, hold: bool) -> Giving {
    Giving {
        to: space(to),
        placement,
        access,
        hold,
    }
}

#[test]
fn a_writer_passes_write_access_to_a_space_it_controls_without_asking_the_others() {
    let shared = worktree(vec![
        accessor("mine", Access::Write, true, own()),
        accessor("other", Access::Write, true, outside()),
    ]);
    let child = giving("child", own(), Access::Write, true);
    assert_eq!(agent().gives_access(&shared, &child), Decision::Yes);
    // A space outside its subtree takes nothing from it.
    let stranger = giving("stranger", outside(), Access::Write, false);
    assert_eq!(
        agent().gives_access(&shared, &stranger),
        Decision::No(PermissionKey::ControlAnySpace)
    );
}

#[test]
fn access_passed_on_is_never_wider_than_the_caller_s() {
    let read_only = worktree(vec![
        accessor("mine", Access::Read, false, own()),
        accessor("other", Access::Write, true, outside()),
    ]);
    let read = giving("child", own(), Access::Read, false);
    assert_eq!(agent().gives_access(&read_only, &read), Decision::Yes);
    let held = giving("child", own(), Access::Read, true);
    assert_eq!(
        agent().gives_access(&read_only, &held),
        Decision::No(PermissionKey::ControlAnySpace)
    );
    let write = giving("child", own(), Access::Write, false);
    assert_eq!(
        agent().gives_access(&read_only, &write),
        Decision::No(PermissionKey::ControlAnySpace)
    );
}

#[test]
fn passing_access_outside_the_subtree_asks_for_the_space_and_the_worktree() {
    let theirs = held_by("other", outside());
    let to = giving("stranger", outside(), Access::Write, true);
    let Decision::Ask(asked) = asking().gives_access(&theirs, &to) else {
        panic!("the caller asks for both");
    };
    let control = |reached: Reached| Asking {
        question: Question::Control,
        reached,
    };
    assert_eq!(
        asked,
        [
            control(space("stranger").into()),
            control(WorktreeId::from("w".to_owned()).into()),
        ]
    );
}

#[test]
fn removal_needs_control_of_every_holder_and_names_the_others() {
    let shared = worktree(vec![
        accessor("mine", Access::Write, true, own()),
        accessor("other", Access::Write, true, outside()),
        accessor("reader", Access::Read, false, outside()),
    ]);
    assert_eq!(
        agent().removes_worktree(&shared),
        Removal::Refused {
            others: vec![space("other")],
            denied_by: PermissionKey::ControlAnySpace,
        }
    );
    assert_eq!(
        asking().removes_worktree(&shared),
        Removal::Ask(vec![Asking {
            question: Question::Control,
            reached: space("other").into(),
        }])
    );
    assert_eq!(root().removes_worktree(&shared), Removal::Yes);
    // A space without a hold keeps nothing from removal.
    let own_alone = worktree(vec![
        accessor("mine", Access::Write, true, own()),
        accessor("reader", Access::Read, false, outside()),
    ]);
    assert_eq!(agent().removes_worktree(&own_alone), Removal::Yes);
}

/// Every placement a space can take.
fn every_placement() -> impl Iterator<Item = Placement> {
    let bools = [false, true];
    bools.into_iter().flat_map(move |own_subtree| {
        bools.into_iter().flat_map(move |read_granted| {
            bools.into_iter().map(move |control_granted| Placement {
                own_subtree,
                read_granted,
                control_granted,
            })
        })
    })
}

#[test]
fn a_caller_that_controls_a_worktree_reads_it() {
    let values = [Acting::Deny, Acting::Propose, Acting::Direct];
    for (read, control) in values.into_iter().flat_map(|r| values.map(|c| (r, c))) {
        for placement in every_placement() {
            for granted in every_placement() {
                let mut held = held_by("writer", placement);
                held.granted = Placement {
                    own_subtree: false,
                    ..granted
                };
                let stances = scoped(read, control);
                if stances.controls_worktree(&held) == Decision::Yes {
                    assert_eq!(
                        stances.reads_worktree(&held),
                        Decision::Yes,
                        "{read:?} {control:?} {placement:?} {granted:?}"
                    );
                }
            }
        }
    }
}
