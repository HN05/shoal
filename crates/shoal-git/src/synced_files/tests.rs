use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::test_support::{git, repository_with};

fn executable(path: &Path) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

#[tokio::test]
async fn a_scan_differs_from_the_last_one_by_each_changed_file() {
    let root = tempfile::tempdir().unwrap();
    let files = [("kept.txt", "kept\n"), ("gone.txt", "gone\n")];
    let repo = repository_with(root.path(), "repo", &files);
    let before = scan(&repo).await.unwrap().tree;
    fs::write(repo.join("new.sh"), "#!/bin/sh\n").unwrap();
    executable(&repo.join("new.sh"));
    fs::remove_file(repo.join("gone.txt")).unwrap();
    fs::write(repo.join(".git/info/exclude"), "built/\n").unwrap();
    fs::create_dir(repo.join("built")).unwrap();
    fs::write(repo.join("built/out"), "built\n").unwrap();

    let after = scan(&repo).await.unwrap().tree;
    let differing = differing(&repo, &before, &after).await.unwrap();

    let summary: Vec<(&str, bool, Option<FileMode>)> = (differing.iter())
        .map(|file| {
            let mode = file.new.as_ref().map(|blob| blob.mode);
            (file.path.as_str(), file.old.is_some(), mode)
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("gone.txt", true, None),
            ("new.sh", false, Some(FileMode::Executable))
        ]
    );
}

#[tokio::test]
async fn files_written_from_a_tree_match_the_copy_that_sent_them() {
    let root = tempfile::tempdir().unwrap();
    let files = [("a.txt", "a\n"), ("b.txt", "b\n")];
    let home = repository_with(root.path(), "home", &files);
    let replica = root.path().join("replica");
    git(
        &home,
        &["worktree", "add", "--detach", replica.to_str().unwrap()],
    );
    fs::write(home.join("a.txt"), "changed\n").unwrap();
    fs::remove_file(home.join("b.txt")).unwrap();
    fs::create_dir(home.join("dir")).unwrap();
    fs::write(home.join("dir/c.txt"), "c\n").unwrap();
    let sent = scan(&home).await.unwrap().tree;
    let synced = scan(&replica).await.unwrap().tree;
    let paths = ["a.txt", "b.txt", "dir/c.txt"];
    let blobs = blobs_at(&home, &sent, &paths).await.unwrap();
    let ids: Vec<&str> = blobs.values().map(|blob| blob.id.as_str()).collect();
    let bytes = read(&home, &ids).await.unwrap();
    for blob in blobs.values() {
        let stored = store(&replica, &[&bytes[&blob.id]]).await.unwrap();
        assert_eq!(stored, std::slice::from_ref(&blob.id));
    }
    let changes: Vec<(&str, Option<&Blob>)> = (paths.iter())
        .map(|path| (*path, blobs.get(*path)))
        .collect();

    let tree = with_files(&replica, &synced, &changes).await.unwrap();
    let last = blobs_at(&replica, &synced, &paths).await.unwrap();
    let files: Vec<Replacing> = (paths.iter())
        .map(|path| Replacing {
            path: (*path).to_owned(),
            new: blobs.get(*path).cloned(),
            replaces: vec![last.get(*path).cloned()],
        })
        .collect();
    let written = write(&replica, &tree, &files).await.unwrap();

    assert_eq!(tree, sent);
    assert_eq!(written.len(), paths.len(), "{written:?}");
    assert_eq!(scan(&replica).await.unwrap().tree, sent);
    assert_eq!(
        fs::read_to_string(replica.join("a.txt")).unwrap(),
        "changed\n"
    );
    assert!(!replica.join("b.txt").exists());
}

#[tokio::test]
async fn a_kept_tree_stays_under_its_ref() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository_with(root.path(), "repo", &[("a.txt", "a\n")]);
    fs::write(repo.join("a.txt"), "lost\n").unwrap();
    let tree = scan(&repo).await.unwrap().tree;

    let under = "refs/shoal/kept/files/w1/";
    let first = keep(&repo, under, &tree, "Kept a.txt").await.unwrap();
    let second = keep(&repo, under, &tree, "Kept a.txt again").await.unwrap();

    assert_eq!(first.reference, "refs/shoal/kept/files/w1/1");
    assert_eq!(second.reference, "refs/shoal/kept/files/w1/2");
    let shown = git(&repo, &["show", &format!("{}:a.txt", first.reference)]);
    assert_eq!(shown, "lost\n");
    let kept_tree = tree_of(&repo, &first.commit).await.unwrap();
    assert_eq!(kept_tree, tree);
}

#[tokio::test]
async fn a_tree_s_paths_are_those_of_its_files_in_every_directory() {
    let root = tempfile::tempdir().unwrap();
    let files = [("a.txt", "a\n"), ("dir/b.txt", "b\n")];
    let repo = repository_with(root.path(), "repo", &[("a.txt", "a\n")]);
    fs::create_dir(repo.join("dir")).unwrap();
    for (file, content) in files {
        fs::write(repo.join(file), content).unwrap();
    }
    std::os::unix::fs::symlink("a.txt", repo.join("link")).unwrap();
    let tree = scan(&repo).await.unwrap().tree;

    let paths = paths(&repo, &tree).await.unwrap();

    assert_eq!(paths, ["a.txt", "dir/b.txt", "link"]);
}

#[tokio::test]
async fn stored_contents_read_back_as_sent_in_order() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository_with(root.path(), "repo", &[("kept.txt", "kept\n")]);
    let contents: [&[u8]; 3] = [b"first\n", b"", b"third\r\n"];

    let ids = store(&repo, &contents).await.unwrap();

    let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let read = read(&repo, &id_refs).await.unwrap();
    let back: Vec<&[u8]> = ids.iter().map(|id| read[id].as_slice()).collect();
    assert_eq!(back, contents);
}
