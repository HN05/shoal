use std::collections::BTreeSet;

use proptest::{collection, prelude::*, sample};
use shoal_core::test_support::properties::config;

use super::*;

const BUILT_IN: &[Skill] = &[
    Skill {
        name: "shoal",
        contents: "shoal",
    },
    Skill {
        name: "review",
        contents: "review",
    },
];

fn names(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn record(managed: &[&str], shadowed: &[&str]) -> Record {
    Record {
        managed: names(managed),
        shadowed: names(shadowed),
    }
}

fn found(entries: &[(&str, Found)]) -> BTreeMap<String, Found> {
    (entries.iter())
        .map(|(name, found)| ((*name).to_owned(), *found))
        .collect()
}

fn installed<'a>(plan: &Plan<'a>) -> Vec<&'a str> {
    plan.install.iter().map(|skill| skill.name).collect()
}

#[test]
fn a_fresh_directory_receives_every_built_in_skill() {
    let plan = plan(&Record::default(), BUILT_IN, &BTreeMap::new());
    assert_eq!(installed(&plan), ["shoal", "review"]);
    assert_eq!(plan.record, record(&["review", "shoal"], &[]));
    assert!(plan.shadowed.is_empty() && plan.retire.is_empty());
}

#[test]
fn a_managed_skill_is_replaced_whatever_it_holds() {
    let entries = found(&[("shoal", Found::Other), ("review", Found::Current)]);
    let plan = plan(&record(&["shoal", "review"], &[]), BUILT_IN, &entries);
    assert_eq!(installed(&plan), ["shoal"]);
    assert_eq!(plan.record, record(&["review", "shoal"], &[]));
}

#[test]
fn a_current_directory_needs_no_change() {
    let managed = record(&["shoal", "review"], &[]);
    let entries = found(&[("shoal", Found::Current), ("review", Found::Current)]);
    let plan = plan(&managed, BUILT_IN, &entries);
    assert!(plan.install.is_empty());
    assert_eq!(plan.record, managed);
}

#[test]
fn a_local_skill_keeps_its_name_and_is_reported_once() {
    // Even a copy of the built-in skill is the user's when Shoal did not
    // record it.
    for local in [Found::Other, Found::Current] {
        let entries = found(&[("shoal", local)]);
        let first = plan(&Record::default(), BUILT_IN, &entries);
        assert_eq!(installed(&first), ["review"]);
        assert_eq!(first.shadowed, ["shoal"]);
        assert_eq!(first.record, record(&["review"], &["shoal"]));
        let again = plan(&first.record, BUILT_IN, &entries);
        assert!(again.shadowed.is_empty(), "{again:?}");
        assert_eq!(again.record, first.record);
    }
}

#[test]
fn a_removed_local_skill_frees_its_name() {
    let plan = plan(&record(&["review"], &["shoal"]), BUILT_IN, &BTreeMap::new());
    assert_eq!(installed(&plan), ["shoal", "review"]);
    assert_eq!(plan.record, record(&["review", "shoal"], &[]));
}

#[test]
fn a_managed_skill_shoal_no_longer_builds_in_is_retired() {
    let entries = found(&[("old", Found::Other)]);
    let plan = plan(&record(&["old"], &[]), BUILT_IN, &entries);
    assert_eq!(plan.retire, ["old"]);
    assert!(!plan.record.managed.contains("old"), "{plan:?}");
}

#[test]
fn the_changes_run_under_every_skill_managed_before_or_after_them() {
    let entries = found(&[("old", Found::Other), ("shoal", Found::Other)]);
    let plan = plan(&record(&["old"], &[]), BUILT_IN, &entries);
    assert_eq!(plan.claimed, record(&["old", "review"], &["shoal"]));
    assert_eq!(plan.record, record(&["review"], &["shoal"]));
}

/// The names a directory's record and entries take: the built-in skills',
/// a retired one and the user's.
const NAMES: [&str; 4] = ["shoal", "review", "old", "notes"];

fn names_from() -> impl Strategy<Value = BTreeSet<String>> {
    sample::subsequence(NAMES.to_vec(), 0..=NAMES.len())
        .prop_map(|names| names.into_iter().map(str::to_owned).collect())
}

fn records() -> impl Strategy<Value = Record> {
    (names_from(), names_from()).prop_map(|(managed, shadowed)| Record { managed, shadowed })
}

fn observations() -> impl Strategy<Value = BTreeMap<String, Found>> {
    let found = prop_oneof![
        Just(Found::Missing),
        Just(Found::Current),
        Just(Found::Other)
    ];
    collection::vec(found, NAMES.len()).prop_map(|found| {
        (NAMES.iter().map(|name| (*name).to_owned()))
            .zip(found)
            .collect()
    })
}

/// What the directory holds once `plan`'s changes are made.
fn applied(found: &BTreeMap<String, Found>, plan: &Plan<'_>) -> BTreeMap<String, Found> {
    let mut found = found.clone();
    for skill in &plan.install {
        found.insert(skill.name.to_owned(), Found::Current);
    }
    for name in &plan.retire {
        found.insert(name.clone(), Found::Missing);
    }
    found
}

proptest! {
    #![proptest_config(config())]

    /// An entry the record does not list is the user's: no plan writes,
    /// replaces or removes it.
    #[test]
    fn a_local_skill_is_never_changed(record in records(), found in observations()) {
        let plan = plan(&record, BUILT_IN, &found);
        for (name, entry) in &found {
            if *entry == Found::Missing || record.managed.contains(name) {
                continue;
            }
            prop_assert!(!installed(&plan).contains(&name.as_str()), "{plan:?}");
            prop_assert!(!plan.retire.contains(name), "{plan:?}");
        }
    }

    /// The record kept while the changes run lists every skill they touch,
    /// and every skill managed before or after them.
    #[test]
    fn the_claim_covers_every_change(record in records(), found in observations()) {
        let plan = plan(&record, BUILT_IN, &found);
        let touched = installed(&plan)
            .into_iter()
            .map(str::to_owned)
            .chain(plan.retire.iter().cloned());
        for name in touched.chain(record.managed.iter().cloned()) {
            prop_assert!(plan.claimed.managed.contains(&name), "{name}: {plan:?}");
        }
        prop_assert!(plan.claimed.managed.is_superset(&plan.record.managed), "{plan:?}");
    }

    /// Each built-in skill ends either managed or shadowed by a local one.
    #[test]
    fn every_built_in_skill_is_managed_or_shadowed(
        record in records(),
        found in observations(),
    ) {
        let plan = plan(&record, BUILT_IN, &found);
        for skill in BUILT_IN {
            let managed = plan.record.managed.contains(skill.name);
            let shadowed = plan.record.shadowed.contains(skill.name);
            prop_assert!(managed != shadowed, "{}: {plan:?}", skill.name);
        }
    }

    /// A pass over what an earlier pass left changes nothing and reports
    /// nothing new.
    #[test]
    fn a_second_pass_changes_nothing(record in records(), found in observations()) {
        let first = plan(&record, BUILT_IN, &found);
        let second = plan(&first.record, BUILT_IN, &applied(&found, &first));
        prop_assert!(second.install.is_empty(), "{second:?}");
        prop_assert!(second.retire.is_empty(), "{second:?}");
        prop_assert!(second.shadowed.is_empty(), "{second:?}");
        prop_assert_eq!(second.record, first.record);
    }
}
