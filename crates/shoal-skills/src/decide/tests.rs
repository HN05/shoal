use std::collections::BTreeSet;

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
