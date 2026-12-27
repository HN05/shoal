use proptest::prelude::*;
use shoal_core::test_support::properties::config;

use super::*;

fn id() -> impl Strategy<Value = WorktreeId> {
    (0..8_u8).prop_map(|n| worktree(&format!("w-{n}")))
}

/// What the hub can hold: no number of two worktrees, nor of a worktree and a
/// spare.
fn held() -> impl Strategy<Value = Held> {
    let rows = proptest::collection::btree_map(id(), (1..14_u32, any::<bool>()), 0..8);
    let spares = proptest::collection::btree_map(1..14_u32, any::<bool>(), 0..6);
    (rows, spares).prop_map(|(rows, spares)| {
        let mut held = Held::default();
        let mut seen = BTreeSet::new();
        for (id, (number, mine)) in rows {
            if seen.insert(number) {
                let of = if mine {
                    &mut held.given
                } else {
                    &mut held.elsewhere
                };
                of.insert(id, WorktreeNumber::new(number));
            }
        }
        for (number, mine) in spares {
            if seen.insert(number) {
                let of = member(if mine { "desk" } else { "laptop" });
                held.spares.insert(WorktreeNumber::new(number), of);
            }
        }
        held
    })
}

fn report() -> impl Strategy<Value = Vec<ReportedWorktree>> {
    proptest::collection::btree_map(id(), 0..14_u32, 0..8).prop_map(|worktrees| {
        (worktrees.into_iter())
            .map(|(worktree, number)| ReportedWorktree {
                worktree,
                number: WorktreeNumber::new(number),
                origin: None,
                removed: false,
            })
            .collect()
    })
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn no_number_names_two_worktrees_and_known_worktrees_keep_theirs(
        held in held(),
        reported in report(),
    ) {
        let desk = member("desk");
        let numbered = number(&held, &desk, &reported);

        let mut after = held.elsewhere.clone();
        for (ReportedWorktree { worktree, .. }, number) in reported.iter().zip(&numbered.numbers) {
            if let Some(kept) = held.elsewhere.get(worktree).or(held.given.get(worktree)) {
                prop_assert_eq!(kept, number, "{:?} lost its number", worktree);
            }
            prop_assert!(number.get() > 0);
            after.insert(worktree.clone(), *number);
        }
        let others = (held.spares.iter()).filter(|(_, of)| **of != desk);
        let all: Vec<WorktreeNumber> = (after.values().copied())
            .chain(numbered.spares.iter().copied())
            .chain(others.map(|(number, _)| *number))
            .collect();
        let distinct: BTreeSet<_> = all.iter().collect();
        prop_assert_eq!(distinct.len(), all.len(), "a number has two uses: {:?}", all);
        prop_assert!(numbered.spares.len() >= SPARES);
    }
}
