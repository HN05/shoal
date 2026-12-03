use std::{fs, os::unix::fs::symlink};

use super::*;

#[test]
fn a_temporary_home_allows_only_what_lies_below_it() {
    let reach = Reach::Below(PathBuf::from("/tmp/home"));
    assert!(reach.allows(Path::new("/tmp/home/.claude/skills")));
    assert!(!reach.allows(Path::new("/tmp/homely/skills")));
    assert!(!reach.allows(Path::new("/home/user/.claude/skills")));
    assert!(!Reach::Nowhere.allows(Path::new("/tmp/home/.claude/skills")));
    assert!(Reach::Anywhere.allows(Path::new("/home/user/.claude/skills")));
}

#[test]
fn a_missing_directory_resolves_through_its_linked_ancestor() {
    let home = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    symlink(elsewhere.path(), home.path().join(".claude")).unwrap();
    let real = resolved(&home.path().join(".claude/skills/new")).unwrap();
    let elsewhere = fs::canonicalize(elsewhere.path()).unwrap();
    assert_eq!(real, elsewhere.join("skills/new"));
}
