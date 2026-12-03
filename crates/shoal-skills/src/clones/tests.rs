use shoal_core::test_support::{git, repository};

use super::*;

#[tokio::test]
async fn a_source_is_cloned_then_followed() {
    let root = tempfile::tempdir().unwrap();
    let remote = repository(root.path(), "remote");
    let url = remote.to_str().unwrap();
    let clones = Clones::new(root.path().join("sources"));
    let fetched = clones.fetch("team", url, None).await.unwrap();
    assert!(matches!(fetched, Fetched::Cloned(_)), "{fetched:?}");
    assert!(clones.apply("team", fetched).await.unwrap());
    assert_eq!(
        clones.fetch("team", url, None).await.unwrap(),
        Fetched::Unchanged
    );

    fs::write(remote.join("SKILL.md"), "new").unwrap();
    git(&remote, &["add", "SKILL.md"]);
    git(&remote, &["commit", "-q", "-m", "new"]);
    let fetched = clones.fetch("team", url, None).await.unwrap();
    assert!(matches!(fetched, Fetched::Moved(_)), "{fetched:?}");
    assert!(clones.apply("team", fetched).await.unwrap());
    let file = clones.path("team").join("SKILL.md");
    assert_eq!(fs::read_to_string(file).unwrap(), "new");
}

#[tokio::test]
async fn a_new_branch_clones_again_and_a_removed_source_goes() {
    let root = tempfile::tempdir().unwrap();
    let remote = repository(root.path(), "remote");
    git(&remote, &["branch", "release"]);
    let url = remote.to_str().unwrap();
    let clones = Clones::new(root.path().join("sources"));
    let fetched = clones.fetch("team", url, None).await.unwrap();
    clones.apply("team", fetched).await.unwrap();
    let release = BranchName::from("release");
    let fetched = clones.fetch("team", url, Some(&release)).await.unwrap();
    assert!(matches!(fetched, Fetched::Cloned(_)), "{fetched:?}");
    clones.apply("team", fetched).await.unwrap();

    let kept = BTreeSet::from(["team".to_owned()]);
    assert_eq!(clones.removals(&kept).unwrap(), Removals::default());
    let removals = clones.removals(&BTreeSet::new()).unwrap();
    assert!(clones.path("team").exists(), "planning removed the clone");
    clones.remove(removals).unwrap();
    assert!(!clones.path("team").exists());
}

#[tokio::test]
async fn a_failed_clone_leaves_nothing_behind() {
    let root = tempfile::tempdir().unwrap();
    let clones = Clones::new(root.path().join("sources"));
    let missing = root.path().join("missing");
    let url = missing.to_str().unwrap();
    assert!(clones.fetch("team", url, None).await.is_err());
    let left: Vec<_> = fs::read_dir(root.path().join("sources")).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
}
