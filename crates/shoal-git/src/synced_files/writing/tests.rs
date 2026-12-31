use std::fs;
use std::path::PathBuf;

use super::super::{blobs_at, differing, scan, with_files};
use super::*;
use crate::test_support::{git, repository_with};

/// A home and a replica that share one repository, as their copies hold
/// the same files.
struct Copies {
    _root: tempfile::TempDir,
    home: PathBuf,
    replica: PathBuf,
}

fn copies(files: &[(&str, &str)]) -> Copies {
    let root = tempfile::tempdir().unwrap();
    let home = repository_with(root.path(), "home", files);
    let replica = root.path().join("replica");
    git(
        &home,
        &["worktree", "add", "--detach", replica.to_str().unwrap()],
    );
    Copies {
        _root: root,
        home,
        replica,
    }
}

impl Copies {
    /// Takes the home's files since `from` into the replica, which holds
    /// `from`, and answers the paths it wrote.
    async fn take_home_since(&self, from: &str) -> BTreeSet<String> {
        let to = scan(&self.home).await.unwrap().tree;
        let changed = differing(&self.home, from, &to).await.unwrap();
        let entries: Vec<(&str, Option<&Blob>)> = (changed.iter())
            .map(|file| (file.path.as_str(), file.new.as_ref()))
            .collect();
        let tree = with_files(&self.replica, from, &entries).await.unwrap();
        assert_eq!(tree, to);
        let files: Vec<Replacing> = (changed.into_iter())
            .map(|file| Replacing {
                path: file.path,
                new: file.new,
                replaces: vec![file.old],
            })
            .collect();
        write(&self.replica, &tree, &files).await.unwrap()
    }
}

#[tokio::test]
async fn a_file_that_became_a_directory_and_back_reaches_the_replica() {
    let copies = copies(&[("d", "file\n")]);
    let first = scan(&copies.home).await.unwrap().tree;
    fs::remove_file(copies.home.join("d")).unwrap();
    fs::create_dir(copies.home.join("d")).unwrap();
    fs::write(copies.home.join("d/x"), "inside\n").unwrap();

    let written = copies.take_home_since(&first).await;

    assert_eq!(written, BTreeSet::from(["d".to_owned(), "d/x".to_owned()]));
    assert_eq!(
        fs::read_to_string(copies.replica.join("d/x")).unwrap(),
        "inside\n"
    );

    let second = scan(&copies.home).await.unwrap().tree;
    fs::remove_dir_all(copies.home.join("d")).unwrap();
    fs::write(copies.home.join("d"), "file again\n").unwrap();

    let written = copies.take_home_since(&second).await;

    assert_eq!(written, BTreeSet::from(["d".to_owned(), "d/x".to_owned()]));
    assert_eq!(
        fs::read_to_string(copies.replica.join("d")).unwrap(),
        "file again\n"
    );
}

#[tokio::test]
async fn a_save_made_after_the_scan_stays() {
    let copies = copies(&[("a.txt", "a\n")]);
    let first = scan(&copies.home).await.unwrap().tree;
    fs::write(copies.home.join("a.txt"), "home\n").unwrap();
    fs::write(copies.replica.join("a.txt"), "mine\n").unwrap();

    let written = copies.take_home_since(&first).await;

    assert!(written.is_empty(), "{written:?}");
    assert_eq!(
        fs::read_to_string(copies.replica.join("a.txt")).unwrap(),
        "mine\n"
    );
}

#[tokio::test]
async fn a_file_of_the_replica_s_own_where_a_new_one_goes_stays() {
    let copies = copies(&[("kept.txt", "kept\n")]);
    let first = scan(&copies.home).await.unwrap().tree;
    fs::write(copies.home.join("notes.txt"), "home's notes\n").unwrap();
    fs::write(copies.replica.join("notes.txt"), "private\n").unwrap();

    let written = copies.take_home_since(&first).await;

    assert!(written.is_empty(), "{written:?}");
    let notes = fs::read_to_string(copies.replica.join("notes.txt")).unwrap();
    assert_eq!(notes, "private\n");
}

#[tokio::test]
async fn nothing_is_deleted_through_a_symlinked_directory() {
    let copies = copies(&[("kept.txt", "kept\n")]);
    fs::create_dir(copies.home.join("d")).unwrap();
    fs::write(copies.home.join("d/x"), "x\n").unwrap();
    let first = scan(&copies.home).await.unwrap().tree;
    fs::remove_dir_all(copies.home.join("d")).unwrap();
    let elsewhere = copies._root.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::write(elsewhere.join("x"), "x\n").unwrap();
    std::os::unix::fs::symlink(&elsewhere, copies.replica.join("d")).unwrap();

    let written = copies.take_home_since(&first).await;

    assert!(written.is_empty(), "{written:?}");
    assert_eq!(fs::read_to_string(elsewhere.join("x")).unwrap(), "x\n");
}

#[tokio::test]
async fn a_change_too_long_for_one_command_line_reaches_the_replica() {
    let copies = copies(&[("kept.txt", "kept\n")]);
    let first = scan(&copies.home).await.unwrap().tree;
    let directory = "d".repeat(100);
    fs::create_dir(copies.home.join(&directory)).unwrap();
    let names: Vec<String> = (0..6000)
        .map(|n| format!("{directory}/{n:0>150}"))
        .collect();
    for name in &names {
        fs::write(copies.home.join(name), name.as_bytes()).unwrap();
    }
    let to = scan(&copies.home).await.unwrap().tree;
    let paths: Vec<&str> = names.iter().map(String::as_str).collect();

    let blobs = blobs_at(&copies.home, &to, &paths).await.unwrap();
    let written = copies.take_home_since(&first).await;

    assert_eq!(blobs.len(), names.len());
    assert_eq!(written.len(), names.len());
    assert_eq!(scan(&copies.replica).await.unwrap().tree, to);
}

#[tokio::test]
async fn a_file_left_out_of_a_scan_is_still_there_until_deleted() {
    let copies = copies(&[("kept.txt", "kept\n")]);
    fs::create_dir(copies.home.join("d")).unwrap();
    fs::write(copies.home.join("d/x"), "x\n").unwrap();

    assert!(still_there(&copies.home, "kept.txt").unwrap());
    assert!(!still_there(&copies.home, "d").unwrap());
    assert!(!still_there(&copies.home, "gone.txt").unwrap());
    assert!(!still_there(&copies.home, "kept.txt/below").unwrap());
}

#[tokio::test]
async fn files_whose_names_git_reads_quoted_change_and_go() {
    let names = ["Icon\r", "\"q\"x", "line\nbreak"];
    let copies = copies(&names.map(|name| (name, "first\n")));
    let first = scan(&copies.home).await.unwrap().tree;
    fs::write(copies.home.join("Icon\r"), "second\n").unwrap();
    fs::write(copies.home.join("line\nbreak"), "second\n").unwrap();
    fs::remove_file(copies.home.join("\"q\"x")).unwrap();

    let written = copies.take_home_since(&first).await;

    assert_eq!(written, names.map(str::to_owned).into());
    let read = |name: &str| fs::read_to_string(copies.replica.join(name)).ok();
    assert_eq!(read("Icon\r").as_deref(), Some("second\n"));
    assert_eq!(read("line\nbreak").as_deref(), Some("second\n"));
    assert_eq!(read("\"q\"x"), None);
}
