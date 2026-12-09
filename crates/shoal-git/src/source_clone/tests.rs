use std::fs;

use super::*;
use crate::test_support::{git, repository};

fn commit(repo: &Path, file: &str, contents: &str) {
    fs::write(repo.join(file), contents).unwrap();
    git(repo, &["add", file]);
    git(repo, &["commit", "-q", "-m", file]);
}

#[tokio::test]
async fn a_clone_follows_its_remote_branch() {
    let root = tempfile::tempdir().unwrap();
    let remote = repository(root.path(), "remote");
    let url = remote.to_str().unwrap();
    let clone = root.path().join("clone");
    super::clone(url, None, &clone).await.unwrap();
    assert!(is_clone_of(&clone, url, None).await.unwrap());
    assert_eq!(fetch(&clone).await.unwrap(), None);

    commit(&remote, "SKILL.md", "new");
    fs::write(clone.join("stray"), "left by hand").unwrap();
    let fetched = fetch(&clone).await.unwrap().expect("the branch moved");
    check_out(&clone, &fetched).await.unwrap();
    assert_eq!(fs::read_to_string(clone.join("SKILL.md")).unwrap(), "new");
    assert!(!clone.join("stray").exists());
    assert_eq!(fetch(&clone).await.unwrap(), None);
}

#[tokio::test]
async fn a_clone_records_the_branch_it_was_made_for() {
    let root = tempfile::tempdir().unwrap();
    let remote = repository(root.path(), "remote");
    git(&remote, &["branch", "release"]);
    let url = remote.to_str().unwrap();
    let clone = root.path().join("clone");
    let release = BranchName::from("release");
    super::clone(url, Some(&release), &clone).await.unwrap();
    assert!(is_clone_of(&clone, url, Some(&release)).await.unwrap());
    assert!(!is_clone_of(&clone, url, None).await.unwrap());
    assert!(
        !is_clone_of(&clone, "https://example.com/other", Some(&release))
            .await
            .unwrap()
    );
}
