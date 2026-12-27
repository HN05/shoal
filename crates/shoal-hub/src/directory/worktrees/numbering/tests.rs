use super::*;

mod properties;

fn member(name: &str) -> MemberId {
    MemberId::from(name.to_owned())
}

fn worktree(id: &str) -> WorktreeId {
    WorktreeId::from(id.to_owned())
}

fn numbers(numbers: &[(&str, u32)]) -> BTreeMap<WorktreeId, WorktreeNumber> {
    (numbers.iter())
        .map(|(id, number)| (worktree(id), WorktreeNumber::new(*number)))
        .collect()
}

fn reported(worktrees: &[(&str, u32)]) -> Vec<ReportedWorktree> {
    (worktrees.iter())
        .map(|(id, number)| ReportedWorktree {
            worktree: worktree(id),
            number: WorktreeNumber::new(*number),
            origin: None,
            removed: false,
        })
        .collect()
}

fn numbered(held: &Held, worktrees: &[(&str, u32)]) -> (Vec<u32>, Vec<u32>) {
    let numbered = number(held, &member("desk"), &reported(worktrees));
    let plain = |numbers: Vec<WorktreeNumber>| numbers.iter().map(|n| n.get()).collect();
    (plain(numbered.numbers), plain(numbered.spares))
}

#[test]
fn a_new_worktree_keeps_the_number_its_machine_gave_while_it_is_free() {
    let held = Held {
        elsewhere: numbers(&[("other", 1)]),
        ..Held::default()
    };

    assert_eq!(numbered(&held, &[("new", 3)]), (vec![3], vec![2, 4, 5]));
}

#[test]
fn a_new_worktree_whose_number_another_holds_takes_the_smallest_free() {
    let held = Held {
        elsewhere: numbers(&[("other", 1), ("third", 2)]),
        ..Held::default()
    };

    assert_eq!(numbered(&held, &[("a", 1), ("b", 2)]).0, [3, 4]);
}

#[test]
fn a_moved_worktree_keeps_its_number_on_its_new_machine() {
    let held = Held {
        elsewhere: numbers(&[("moved", 12)]),
        ..Held::default()
    };

    assert_eq!(numbered(&held, &[("moved", 4)]).0, [12]);
}

#[test]
fn a_worktree_keeps_the_number_of_an_answer_its_machine_lost() {
    let held = Held {
        elsewhere: numbers(&[("other", 1)]),
        given: numbers(&[("mine", 2)]),
        ..Held::default()
    };

    assert_eq!(numbered(&held, &[("mine", 1)]).0, [2]);
}

#[test]
fn a_spare_goes_to_its_own_machine_alone() {
    let held = Held {
        spares: BTreeMap::from([
            (WorktreeNumber::new(1), member("desk")),
            (WorktreeNumber::new(2), member("laptop")),
        ]),
        ..Held::default()
    };

    let (numbers, spares) = numbered(&held, &[("a", 1), ("b", 2)]);

    assert_eq!(numbers, [1, 3]);
    assert_eq!(spares, [4, 5, 6]);
}
