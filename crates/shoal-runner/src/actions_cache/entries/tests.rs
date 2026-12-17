use super::*;

fn reserved() -> Entry {
    Entry {
        key: "deps".into(),
        version: "v1".into(),
        scope: "refs/heads/main".into(),
        created_at: UnixTime::from_seconds(10),
        used_at: UnixTime::from_seconds(10),
        complete: false,
    }
}

#[test]
fn a_committed_upload_becomes_a_complete_entry_with_its_archive() {
    let root = tempfile::tempdir().unwrap();
    let entries = Entries::new(root.path().join("actions"));
    let id = entries.reserve(&reserved()).unwrap();
    fs::write(entries.upload(id), b"archive").unwrap();
    entries.commit(id, reserved()).unwrap();

    let listed = entries.list().unwrap().entries;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].0, id);
    assert!(listed[0].1.complete);
    assert_eq!(fs::read(entries.archive(id)).unwrap(), b"archive");
}

#[test]
fn an_upload_without_chunks_commits_an_empty_archive() {
    let root = tempfile::tempdir().unwrap();
    let entries = Entries::new(root.path().to_owned());
    let id = entries.reserve(&reserved()).unwrap();
    entries.commit(id, reserved()).unwrap();
    assert_eq!(fs::read(entries.archive(id)).unwrap(), b"");
}

#[test]
fn a_commit_retried_after_its_rename_keeps_the_archive() {
    let root = tempfile::tempdir().unwrap();
    let entries = Entries::new(root.path().to_owned());
    let id = entries.reserve(&reserved()).unwrap();
    fs::write(entries.upload(id), b"archive").unwrap();
    // A crash after the rename leaves the archive in place, the entry
    // incomplete.
    fs::rename(entries.upload(id), entries.archive(id)).unwrap();
    entries.commit(id, reserved()).unwrap();
    assert!(entries.read(id).unwrap().unwrap().complete);
    assert_eq!(fs::read(entries.archive(id)).unwrap(), b"archive");
}

#[test]
fn a_use_is_recorded_and_a_deleted_entry_is_gone() {
    let root = tempfile::tempdir().unwrap();
    let entries = Entries::new(root.path().to_owned());
    let id = entries.reserve(&reserved()).unwrap();
    let later = UnixTime::from_seconds(20);
    entries.used(id, reserved(), later).unwrap();
    assert_eq!(entries.read(id).unwrap().unwrap().used_at, later);
    entries.delete(id).unwrap();
    assert_eq!(entries.read(id).unwrap(), None);
    assert!(entries.list().unwrap().entries.is_empty());
}

#[test]
fn directories_without_a_record_are_left_out() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("12")).unwrap();
    fs::create_dir(root.path().join("trash")).unwrap();
    let listing = Entries::new(root.path().to_owned()).list().unwrap();
    assert!(listing.entries.is_empty() && listing.unreadable.is_empty());
}

#[test]
fn an_unreadable_record_is_listed_apart_from_the_others() {
    let root = tempfile::tempdir().unwrap();
    let entries = Entries::new(root.path().to_owned());
    let readable = entries.reserve(&reserved()).unwrap();
    let broken = entries.reserve(&reserved()).unwrap();
    fs::write(entries.entry_dir(broken).join(RECORD), b"{").unwrap();
    let listing = entries.list().unwrap();
    assert_eq!(listing.entries.len(), 1);
    assert_eq!(listing.entries[0].0, readable);
    assert_eq!(listing.unreadable, [broken]);
}
