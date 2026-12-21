use super::*;
use shoal_protocol::config::permissions::Acting;

use crate::callers::reach::Stance;

const NEEDS: [Need; 7] = [
    Need::Read(Reading::Only),
    Need::Read(Reading::Recording),
    Need::ReadControlled(Reading::Only),
    Need::ReadControlled(Reading::Recording),
    Need::Control,
    Need::Own,
    Need::Below,
];

const VALUES: [Acting; 3] = [Acting::Deny, Acting::Propose, Acting::Direct];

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

fn root() -> Stances {
    let stance = Stance {
        every_space: true,
        key: Acting::Deny,
    };
    Stances {
        read: stance,
        control: stance,
    }
}

fn subtree() -> Target {
    Target {
        own: false,
        ..Target::own()
    }
}

fn outside() -> Target {
    Target::default()
}

fn read_worktree() -> Target {
    Target {
        reads_worktree: true,
        ..outside()
    }
}

fn no(reason: Reason) -> Verdict {
    Verdict::No(reason.into())
}

/// Every target a request can name.
fn every_target() -> impl Iterator<Item = Target> {
    let bools = [false, true];
    bools.into_iter().flat_map(move |own_subtree| {
        bools.into_iter().flat_map(move |read_granted| {
            bools.into_iter().flat_map(move |control_granted| {
                bools.into_iter().flat_map(move |own| {
                    bools.into_iter().map(move |reads_worktree| Target {
                        placement: Placement {
                            own_subtree,
                            read_granted,
                            control_granted,
                        },
                        own,
                        reads_worktree,
                    })
                })
            })
        })
    })
}

fn every_stances() -> impl Iterator<Item = Stances> {
    VALUES
        .into_iter()
        .flat_map(|read| VALUES.into_iter().map(move |control| scoped(read, control)))
        .chain([root()])
}

#[test]
fn the_root_meets_every_need_but_own_outside_its_own_space() {
    for need in NEEDS {
        let expected = match need {
            Need::Own => no(Reason::NotOwn),
            _ => Verdict::Yes,
        };
        assert_eq!(root().meets(need, outside()), expected, "{need:?}");
    }
}

#[test]
fn a_scoped_caller_meets_every_need_but_below_in_its_own_space() {
    for (read, control) in [
        (Acting::Deny, Acting::Deny),
        (Acting::Direct, Acting::Direct),
    ] {
        for need in NEEDS {
            let expected = match need {
                Need::Below => no(Reason::Own),
                _ => Verdict::Yes,
            };
            let verdict = scoped(read, control).meets(need, Target::own());
            assert_eq!(verdict, expected, "{need:?} under {read}/{control}");
        }
    }
}

#[test]
fn a_scoped_caller_meets_every_need_but_own_in_its_subtree() {
    for need in NEEDS {
        let expected = match need {
            Need::Own => no(Reason::NotOwn),
            _ => Verdict::Yes,
        };
        let verdict = scoped(Acting::Deny, Acting::Deny).meets(need, subtree());
        assert_eq!(verdict, expected, "{need:?}");
    }
}

#[test]
fn outside_its_subtree_a_denied_caller_meets_no_need() {
    let stances = scoped(Acting::Deny, Acting::Deny);
    for need in NEEDS {
        let expected = match need {
            Need::Own => no(Reason::NotOwn),
            _ => no(Reason::Denied(need.question().key())),
        };
        assert_eq!(stances.meets(need, outside()), expected, "{need:?}");
    }
}

#[test]
fn outside_its_subtree_read_any_space_takes_only_the_read_needs() {
    let stances = scoped(Acting::Direct, Acting::Deny);
    let read = Refusal {
        reason: Reason::Denied(PermissionKey::ControlAnySpace),
        names_coordinator: true,
    };
    for need in NEEDS {
        let expected = match need {
            Need::Read(_) => Verdict::Yes,
            Need::Own => no(Reason::NotOwn),
            _ => Verdict::No(read),
        };
        assert_eq!(stances.meets(need, outside()), expected, "{need:?}");
    }
}

#[test]
fn a_denied_refusal_names_the_permission_that_denies_it() {
    let message = Reason::Denied(PermissionKey::ReadAnySpace).message(&"s3");
    assert!(
        message.contains("this space's read_any_space permission is \"deny\""),
        "{message}"
    );
}

#[test]
fn outside_its_subtree_a_proposing_caller_asks_under_the_needs_question() {
    let stances = scoped(Acting::Propose, Acting::Propose);
    let refusal = Reason::Outside.into();
    for need in NEEDS {
        let expected = match need {
            Need::Own => no(Reason::NotOwn),
            need => Verdict::Ask(need.question(), refusal),
        };
        assert_eq!(stances.meets(need, outside()), expected, "{need:?}");
    }
}

#[test]
fn a_reader_only_reads_the_space_whose_worktree_its_space_reads() {
    let stances = scoped(Acting::Deny, Acting::Deny);
    for need in NEEDS {
        let expected = match need {
            Need::Read(_) | Need::ReadControlled(_) => Verdict::Yes,
            Need::Control | Need::Below => no(Reason::Reader),
            Need::Own => no(Reason::NotOwn),
        };
        assert_eq!(stances.meets(need, read_worktree()), expected, "{need:?}");
    }
}

#[test]
fn a_reader_asks_to_change_the_space_it_reads_where_its_key_proposes() {
    let stances = scoped(Acting::Deny, Acting::Propose);
    let verdict = stances.meets(Need::Control, read_worktree());
    let expected = Verdict::Ask(Question::Control, Reason::Reader.into());
    assert_eq!(verdict, expected);
}

#[test]
fn only_a_read_that_records_nothing_changes_nothing() {
    for need in NEEDS {
        let expected = matches!(
            need,
            Need::Read(Reading::Only) | Need::ReadControlled(Reading::Only)
        );
        assert_eq!(need.changes_nothing(), expected, "{need:?}");
    }
}

#[test]
fn a_need_asks_only_under_its_own_question() {
    for stances in every_stances() {
        for target in every_target() {
            for need in NEEDS {
                if let Verdict::Ask(question, _) = stances.meets(need, target) {
                    assert_eq!(question, need.question(), "{need:?} {stances:?} {target:?}");
                }
            }
        }
    }
}

#[test]
fn a_caller_that_meets_a_change_meets_the_reads() {
    for stances in every_stances() {
        for target in every_target() {
            if stances.meets(Need::Control, target) == Verdict::Yes {
                for need in [
                    Need::ReadControlled(Reading::Only),
                    Need::Read(Reading::Only),
                ] {
                    let verdict = stances.meets(need, target);
                    assert_eq!(verdict, Verdict::Yes, "{need:?} {stances:?} {target:?}");
                }
            }
        }
    }
}

#[test]
fn a_listing_takes_what_the_decision_admits() {
    let own = SpaceId::from("own".to_owned());
    let other = SpaceId::from("other".to_owned());
    for need in NEEDS {
        for (id, is_own) in [(&own, true), (&other, false)] {
            for within in [false, true] {
                for reads_worktree in [false, true] {
                    let reach = Reach {
                        need,
                        own: own.clone(),
                        root: Some(own.clone()),
                        granted: Vec::new(),
                        within: Some(match within {
                            true => vec![id.clone()],
                            false => Vec::new(),
                        }),
                        read_worktrees: match reads_worktree {
                            true => vec![id.clone()],
                            false => Vec::new(),
                        },
                        confined: true,
                    };
                    let target = Target {
                        placement: Placement {
                            own_subtree: within,
                            ..Placement::default()
                        },
                        own: is_own,
                        reads_worktree,
                    };
                    let decided = scoped(Acting::Deny, Acting::Deny).meets(need, target);
                    let case =
                        format!("{need:?} own {is_own} within {within} read {reads_worktree}");
                    assert_eq!(reach.takes(id), decided == Verdict::Yes, "{case}");
                }
            }
        }
    }
}

#[test]
fn a_listing_of_every_space_takes_each_but_where_the_need_names_its_own() {
    let own = SpaceId::from("own".to_owned());
    let other = SpaceId::from("other".to_owned());
    for need in NEEDS {
        let reach = Reach {
            need,
            own: own.clone(),
            root: None,
            granted: Vec::new(),
            within: None,
            read_worktrees: Vec::new(),
            confined: true,
        };
        assert_eq!(reach.takes(&own), need != Need::Below, "{need:?}");
        assert_eq!(reach.takes(&other), need != Need::Own, "{need:?}");
    }
}

#[test]
fn a_listing_for_a_caller_its_scope_does_not_confine_takes_every_space() {
    let own = SpaceId::root();
    let other = SpaceId::from("other".to_owned());
    for need in NEEDS {
        let reach = Reach {
            need,
            own: own.clone(),
            root: None,
            granted: Vec::new(),
            within: None,
            read_worktrees: Vec::new(),
            confined: false,
        };
        assert!(reach.takes(&own) && reach.takes(&other), "{need:?}");
    }
}

#[test]
fn what_the_placement_settles_the_stances_do_not_change() {
    for target in every_target() {
        for need in NEEDS {
            let Some(settled) = need.settled(&target) else {
                continue;
            };
            for stances in every_stances() {
                let answered = stances.answer(need.question(), target.placement);
                let reads = stances.answer(Question::Read, target.placement) == Answer::Yes;
                let verdict = need.admits(answered, reads, &target);
                assert_eq!(verdict, settled, "{need:?} {stances:?} {target:?}");
            }
        }
    }
}
