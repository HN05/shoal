use std::fs;

use shoal_protocol::test_support::repository;

use super::*;

/// Save a complete entry of `key` in `repository`, last used at `used_at`.
fn saved(repository: &Repository, key: &str, used_at: i64) -> (Entries, EntryId) {
    let entries = Entries::new(Layout::of(repository).actions().unwrap());
    let used_at = UnixTime::from_seconds(used_at);
    let entry = Entry {
        key: key.into(),
        version: "v1".into(),
        scope: "refs/heads/main".into(),
        created_at: used_at,
        used_at,
        complete: false,
    };
    let id = entries.reserve(&entry).unwrap();
    entries.commit(id, entry).unwrap();
    (entries, id)
}

#[test]
fn eviction_takes_unreadable_entries_first_then_the_least_recently_used() {
    let root = tempfile::tempdir().unwrap();
    let repository = |name: &str| repository(name, &root.path().join(name).join("checkout"));
    let (first, second) = (repository("first"), repository("second"));
    let (_, newer) = saved(&first, "new", 20);
    let (_, older) = saved(&second, "old", 10);
    let (entries, broken) = saved(&first, "broken", 30);
    fs::write(entries.entry_dir(broken).join("entry.json"), b"{").unwrap();
    let order: Vec<EntryId> = eviction_order(&[first, second])
        .iter()
        .map(|evictable| evictable.id)
        .collect();
    assert_eq!(order, [broken, older, newer]);
}
