//! Rules the hub's numbering of repositories keeps for every report.
use std::collections::HashMap;

use proptest::prelude::*;
use shoal_core::test_support::properties::config;

use super::*;

fn key() -> impl Strategy<Value = Key> {
    prop_oneof![
        (0..6_u8).prop_map(|n| origin(&format!("origin-{n}"))),
        (0..2_u8, 0..3_u8).prop_map(|(m, r)| lone(&format!("m{m}"), &format!("r{r}"))),
    ]
}

/// Numbers the hub holds, one key to a number.
fn held_numbers() -> impl Strategy<Value = BTreeMap<Key, RepositoryNumber>> {
    proptest::collection::btree_map(key(), 1..10_u32, 0..6).prop_map(|map| {
        let mut seen = BTreeSet::new();
        (map.into_iter())
            .filter(|(_, number)| seen.insert(*number))
            .map(|(key, number)| (key, RepositoryNumber::new(number)))
            .collect()
    })
}

fn report() -> impl Strategy<Value = Vec<(Key, RepositoryNumber)>> {
    proptest::collection::vec((key(), (0..10_u32).prop_map(RepositoryNumber::new)), 0..6)
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn distinct_keys_hold_distinct_numbers_and_numbered_keys_keep_theirs(
        held in held_numbers(),
        dropped in proptest::collection::hash_set(key(), 0..3),
        reported in report(),
    ) {
        let mut listed = listed(&held, &reported);
        for key in &dropped {
            if !reported.iter().any(|(reported, _)| reported == key) {
                listed.remove(key);
            }
        }
        let numbered = number(&held, &listed, &reported);

        let mut after: HashMap<Key, RepositoryNumber> = (held.iter())
            .filter(|(key, _)| listed.contains(*key))
            .map(|(key, number)| (key.clone(), *number))
            .collect();
        for (key, number) in &numbered.taken {
            prop_assert!(after.insert(key.clone(), *number).is_none(), "{key:?} numbered twice");
        }
        let distinct: BTreeSet<_> = after.values().collect();
        prop_assert_eq!(distinct.len(), after.len(), "a number names two keys: {:?}", after);
        for ((key, _), number) in reported.iter().zip(&numbered.numbers) {
            prop_assert_eq!(after.get(key), Some(number));
            if let Some(held) = held.get(key) {
                prop_assert_eq!(held, number, "{:?} lost its number", key);
            }
            prop_assert!(number.get() > 0);
        }
        let unlisted = (held.iter()).filter(|(key, _)| !listed.contains(*key));
        let freed: BTreeSet<_> = unlisted.map(|(_, number)| *number).collect();
        prop_assert_eq!(numbered.freed.iter().copied().collect::<BTreeSet<_>>(), freed);
    }
}
