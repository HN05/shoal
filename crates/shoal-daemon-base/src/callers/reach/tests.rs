use super::*;

const VALUES: [Acting; 3] = [Acting::Deny, Acting::Propose, Acting::Direct];

/// A scoped caller's stances: no yes for every space, and the given value
/// of each key.
fn scoped(read: Acting, control: Acting) -> Stances {
    Stances {
        read: Stance {
            every_space: false,
            key: read,
        },
        control: Stance {
            every_space: false,
            key: control,
        },
    }
}

/// The root's stances, whose `Requester` answers yes to both questions
/// whatever its keys hold.
fn root(read: Acting, control: Acting) -> Stances {
    let mut stances = scoped(read, control);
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

/// Every value of both keys.
fn every_key_pair() -> impl Iterator<Item = (Acting, Acting)> {
    VALUES
        .into_iter()
        .flat_map(|read| VALUES.into_iter().map(move |control| (read, control)))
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

/// Every stance a caller can hold, the root's and a scoped caller's.
fn every_stances() -> impl Iterator<Item = Stances> {
    every_key_pair().flat_map(|(read, control)| {
        [false, true].into_iter().flat_map(move |read_every| {
            [false, true].into_iter().map(move |control_every| {
                let mut stances = scoped(read, control);
                stances.read.every_space = read_every;
                stances.control.every_space = control_every;
                stances
            })
        })
    })
}

#[test]
fn the_root_reads_and_controls_every_space_whatever_its_keys_hold() {
    for (read, control) in every_key_pair() {
        for question in Question::ALL {
            let answer = root(read, control).answer(question, outside());
            assert_eq!(answer, Answer::Yes, "{question:?} under {read}/{control}");
        }
    }
}

#[test]
fn a_caller_reads_and_controls_its_own_subtree_whatever_its_keys_hold() {
    for (read, control) in every_key_pair() {
        for question in Question::ALL {
            let answer = scoped(read, control).answer(question, own());
            assert_eq!(answer, Answer::Yes, "{question:?} under {read}/{control}");
        }
    }
}

#[test]
fn read_any_space_decides_a_read_outside_the_subtree_where_control_is_denied() {
    let read = |value| scoped(value, Acting::Deny).answer(Question::Read, outside());
    assert_eq!(read(Acting::Direct), Answer::Yes);
    assert_eq!(
        read(Acting::Propose),
        Answer::Ask(PermissionKey::ReadAnySpace)
    );
    assert_eq!(read(Acting::Deny), Answer::No);
}

#[test]
fn control_any_space_decides_control_outside_the_subtree_whatever_read_any_space_holds() {
    for read in VALUES {
        let control = |value| scoped(read, value).answer(Question::Control, outside());
        assert_eq!(control(Acting::Direct), Answer::Yes, "under {read}");
        let asks = Answer::Ask(PermissionKey::ControlAnySpace);
        assert_eq!(control(Acting::Propose), asks, "under {read}");
        assert_eq!(control(Acting::Deny), Answer::No, "under {read}");
    }
}

#[test]
fn a_caller_that_controls_every_space_reads_every_space() {
    let answer = scoped(Acting::Deny, Acting::Direct).answer(Question::Read, outside());
    assert_eq!(answer, Answer::Yes);
}

#[test]
fn a_read_outside_the_subtree_asks_under_read_any_space_where_both_keys_propose() {
    let answer = scoped(Acting::Propose, Acting::Propose).answer(Question::Read, outside());
    assert_eq!(answer, Answer::Ask(PermissionKey::ReadAnySpace));
}

#[test]
fn a_grant_to_read_lets_the_command_read_but_not_control() {
    let placement = Placement {
        read_granted: true,
        ..outside()
    };
    let stances = scoped(Acting::Propose, Acting::Propose);
    assert_eq!(stances.answer(Question::Read, placement), Answer::Yes);
    let asks = Answer::Ask(PermissionKey::ControlAnySpace);
    assert_eq!(stances.answer(Question::Control, placement), asks);
}

#[test]
fn a_grant_to_control_lets_the_command_read_too() {
    let placement = Placement {
        control_granted: true,
        ..outside()
    };
    let stances = scoped(Acting::Deny, Acting::Propose);
    assert_eq!(stances.answer(Question::Read, placement), Answer::Yes);
    assert_eq!(stances.answer(Question::Control, placement), Answer::Yes);
}

#[test]
fn a_caller_that_controls_a_space_reads_it() {
    for stances in every_stances() {
        for placement in every_placement() {
            if stances.answer(Question::Control, placement) == Answer::Yes {
                let read = stances.answer(Question::Read, placement);
                assert_eq!(read, Answer::Yes, "{stances:?} at {placement:?}");
            }
        }
    }
}

#[test]
fn an_answer_asks_only_under_its_own_questions_key_where_that_key_proposes() {
    for stances in every_stances() {
        for placement in every_placement() {
            for question in Question::ALL {
                if let Answer::Ask(key) = stances.answer(question, placement) {
                    assert_eq!(key, question.key(), "{stances:?} at {placement:?}");
                    let held = stances.of(question).key;
                    assert_eq!(held, Acting::Propose, "{stances:?} at {placement:?}");
                }
            }
        }
    }
}

/// Whether `stances` answers yes to `question` for every space, which
/// `granted` may let the command take through space 0.
fn everywhere(stances: Stances, question: Question, granted: Option<&Grant>) -> bool {
    stances.answer(question, Placement::of_root(granted)) == Answer::Yes
}

#[test]
fn a_grant_of_space_zero_answers_yes_everywhere_for_its_question() {
    let stances = scoped(Acting::Propose, Acting::Propose);
    let read = Grant {
        read: vec![SpaceId::root()],
        ..Grant::default()
    };
    assert!(everywhere(stances, Question::Read, Some(&read)));
    assert!(!everywhere(stances, Question::Control, Some(&read)));
    let control = Grant {
        control: vec![SpaceId::root()],
        ..Grant::default()
    };
    assert!(everywhere(stances, Question::Read, Some(&control)));
    assert!(everywhere(stances, Question::Control, Some(&control)));
    assert!(!everywhere(stances, Question::Read, None));
}

#[test]
fn a_direct_key_answers_yes_everywhere_for_its_question() {
    let stances = scoped(Acting::Direct, Acting::Deny);
    assert!(everywhere(stances, Question::Read, None));
    assert!(!everywhere(stances, Question::Control, None));
}

#[test]
fn a_command_asks_to_take_a_space_where_either_key_proposes() {
    for (read, control) in every_key_pair() {
        let proposes = read == Acting::Propose || control == Acting::Propose;
        assert_eq!(
            scoped(read, control).ask_any(),
            proposes,
            "{read:?} {control:?}"
        );
    }
}
