use proptest::prelude::*;
use shoal_core::test_support::properties::config;

use super::*;

fn number(number: u32) -> WorktreeNumber {
    WorktreeNumber::new(number)
}

fn numbers(numbers: &[u32]) -> Vec<WorktreeNumber> {
    numbers.iter().copied().map(number).collect()
}

fn held(worktrees: &[(&str, u32)]) -> Vec<Holding> {
    (worktrees.iter())
        .map(|(id, held)| Holding {
            worktree: WorktreeId::from((*id).to_owned()),
            number: number(*held),
        })
        .collect()
}

fn given(worktrees: &[(&str, u32)]) -> Vec<NumberedWorktree> {
    (held(worktrees).into_iter())
        .map(|Holding { worktree, number }| NumberedWorktree { worktree, number })
        .collect()
}

fn changed(
    held: &[Holding],
    given: &[NumberedWorktree],
    spares: &[u32],
) -> Vec<(String, u32, u32)> {
    (renumbering(held, given, &numbers(spares)).into_iter())
        .map(|(id, from, to)| (id.to_string(), from.get(), to.get()))
        .collect()
}

#[test]
fn a_new_worktree_takes_a_spare_then_one_above_all_and_without_a_hub_the_smallest_free() {
    assert_eq!(next(numbers(&[1, 4]), &numbers(&[4, 6])), 6);
    assert_eq!(next(numbers(&[1, 4, 6]), &numbers(&[4, 6])), 7);
    assert_eq!(next(numbers(&[1, 4]), &[]), 2);
}

#[test]
fn two_worktrees_swap_their_numbers() {
    let held = held(&[("a", 1), ("b", 2)]);
    let given = given(&[("a", 2), ("b", 1), ("elsewhere", 7)]);

    assert_eq!(
        changed(&held, &given, &[]),
        [("a".into(), 1, 2), ("b".into(), 2, 1)]
    );
}

#[test]
fn a_worktree_the_hub_has_yet_to_number_moves_to_a_spare_for_one_it_numbers() {
    let held = held(&[("new", 3), ("a", 1)]);

    assert_eq!(
        changed(&held, &given(&[("a", 3)]), &[5, 6]),
        [("new".into(), 3, 5), ("a".into(), 1, 3)]
    );
}

fn worktrees() -> impl Strategy<Value = Vec<(u8, u32)>> {
    proptest::collection::btree_map(1..12_u32, 0..8_u8, 0..6).prop_map(|numbered| {
        let mut seen = BTreeSet::new();
        (numbered.into_iter())
            .filter(|(_, id)| seen.insert(*id))
            .map(|(number, id)| (id, number))
            .collect()
    })
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn worktrees_hold_distinct_numbers_afterwards_and_the_hub_s_where_it_gives_one(
        before in worktrees(),
        hub in worktrees(),
        spares in proptest::collection::btree_set(1..16_u32, 0..4),
    ) {
        let named = |worktrees: &[(u8, u32)]| -> Vec<Holding> {
            (worktrees.iter())
                .map(|(id, held)| Holding {
                    worktree: WorktreeId::from(format!("w-{id}")),
                    number: number(*held),
                })
                .collect()
        };
        let (held, hub) = (named(&before), named(&hub));
        let given: Vec<NumberedWorktree> = (hub.iter().cloned())
            .map(|Holding { worktree, number }| NumberedWorktree { worktree, number })
            .collect();
        let spares: Vec<_> = spares.into_iter().map(number).collect();
        let mut after: BTreeMap<_, _> = (held.into_iter())
            .map(|holding| (holding.worktree, holding.number))
            .collect();
        let holdings: Vec<Holding> = (after.iter())
            .map(|(worktree, number)| Holding { worktree: worktree.clone(), number: *number })
            .collect();
        for (worktree, from, to) in renumbering(&holdings, &given, &spares) {
            prop_assert_eq!(after.insert(worktree, to), Some(from));
        }
        let distinct: BTreeSet<_> = after.values().collect();
        prop_assert_eq!(distinct.len(), after.len(), "{:?}", after);
        for holding in &hub {
            if let Some(number) = after.get(&holding.worktree) {
                prop_assert_eq!(number, &holding.number);
            }
        }
    }
}
