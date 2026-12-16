use proptest::prelude::*;
use std::time::Duration;

use super::*;

fn entry(key: &str, scope: &str, created: i64) -> Entry {
    Entry {
        key: key.into(),
        version: "v1".into(),
        scope: scope.into(),
        created_at: UnixTime::from_seconds(created),
        used_at: UnixTime::from_seconds(created),
        complete: true,
    }
}

fn ids(entries: Vec<Entry>) -> Vec<(EntryId, Entry)> {
    (entries.into_iter().enumerate())
        .map(|(index, entry)| (EntryId::from_bits(index as u64), entry))
        .collect()
}

fn found<'a>(entries: &'a [(EntryId, Entry)], keys: &[&str], scopes: &[&str]) -> Option<&'a Entry> {
    let keys: Vec<String> = keys.iter().map(|key| (*key).to_owned()).collect();
    let scopes: Vec<String> = scopes.iter().map(|scope| (*scope).to_owned()).collect();
    restored(entries, &keys, "v1", &scopes).map(|(_, entry)| entry)
}

const BRANCH: &str = "refs/heads/feature";
const MAIN: &str = "refs/heads/main";

#[test]
fn the_own_scope_wins_over_an_exact_match_in_the_default_branch() {
    let entries = ids(vec![
        entry("deps-abc", MAIN, 1),
        entry("deps-old", BRANCH, 1),
    ]);
    let restored = found(&entries, &["deps-abc", "deps-"], &[BRANCH, MAIN]).unwrap();
    assert_eq!(restored.key, "deps-old");
}

#[test]
fn an_exact_key_wins_over_a_newer_prefix_match() {
    let entries = ids(vec![
        entry("deps-abc", MAIN, 1),
        entry("deps-abcd", MAIN, 2),
    ]);
    assert_eq!(
        found(&entries, &["deps-abc"], &[MAIN]).unwrap().key,
        "deps-abc"
    );
}

#[test]
fn the_newest_prefix_match_wins() {
    let entries = ids(vec![entry("deps-1", MAIN, 1), entry("deps-2", MAIN, 2)]);
    assert_eq!(found(&entries, &["deps-"], &[MAIN]).unwrap().key, "deps-2");
}

#[test]
fn an_unfinished_entry_another_version_or_another_scope_is_never_restored() {
    let mut unfinished = entry("deps", MAIN, 1);
    unfinished.complete = false;
    let mut other_version = entry("deps", MAIN, 1);
    other_version.version = "v2".into();
    let pull = entry("deps", "refs/pull/3/head", 1);
    let entries = ids(vec![unfinished, other_version, pull]);
    assert_eq!(found(&entries, &["deps"], &[BRANCH, MAIN]), None);
}

#[test]
fn eviction_takes_abandoned_uploads_then_the_least_recently_used() {
    let now = UnixTime::from_seconds(100_000);
    let mut used_late = entry("late", MAIN, 1);
    used_late.used_at = now - Duration::from_secs(10);
    let used_early = entry("early", MAIN, 2);
    let mut uploading = entry("uploading", MAIN, 3);
    (uploading.complete, uploading.used_at) = (false, now);
    let mut abandoned = entry("abandoned", MAIN, 4);
    abandoned.complete = false;
    let order = eviction_order(
        vec![used_late, used_early, uploading, abandoned]
            .into_iter()
            .map(|e| ((), e))
            .collect(),
        now,
    );
    let keys: Vec<&str> = order.iter().map(|(_, entry)| entry.key.as_str()).collect();
    assert_eq!(keys, ["abandoned", "early", "late"]);
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn a_job_restores_only_from_its_scopes(
        scopes in prop::collection::vec(0..4u8, 0..4),
        saved in prop::collection::vec((0..4u8, 0..3u8, any::<bool>()), 0..12),
    ) {
        let name = |scope: u8| format!("refs/heads/b{scope}");
        let entries = ids(saved.iter().map(|(scope, key, complete)| Entry {
            complete: *complete,
            ..entry(&format!("k{key}"), &name(*scope), 1)
        }).collect());
        let scopes: Vec<String> = scopes.into_iter().map(name).collect();
        let restored = restored(&entries, &["k".to_owned()], "v1", &scopes);
        if let Some((_, entry)) = restored {
            prop_assert!(entry.complete);
            prop_assert!(scopes.contains(&entry.scope));
        } else {
            prop_assert!(!entries.iter().any(|(_, entry)| entry.complete && scopes.contains(&entry.scope)));
        }
    }

    #[test]
    fn an_entry_id_reads_back_and_stays_safe_for_javascript(bits in any::<u64>()) {
        let id = EntryId::from_bits(bits);
        prop_assert!(id.get() >= 1 && id.get() < 1 << 53);
        prop_assert_eq!(EntryId::parse(&id.get().to_string()), Some(id));
    }
}
