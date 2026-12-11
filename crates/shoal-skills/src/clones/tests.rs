use shoal_core::test_support::{git, repository};

use super::*;

#[tokio::test]
async fn a_source_is_cloned_then_followed() {
    let root = tempfile::tempdir().unwrap();
    let remote = repository(root.path(), "remote");
    let url = remote.to_str().unwrap();
    let clones = Clones::new(root.path().join("sources"));
    let turn = clones.turn("team").await;
    let fetched = clones.fetch(&turn, url, None).await.unwrap();
    assert!(matches!(fetched, Fetched::Cloned(_)), "{fetched:?}");
    assert!(clones.apply(&turn, fetched).await.unwrap());
    assert_eq!(
        clones.fetch(&turn, url, None).await.unwrap(),
        Fetched::Unchanged
    );

    fs::write(remote.join("SKILL.md"), "new").unwrap();
    git(&remote, &["add", "SKILL.md"]);
    git(&remote, &["commit", "-q", "-m", "new"]);
    let fetched = clones.fetch(&turn, url, None).await.unwrap();
    assert!(matches!(fetched, Fetched::Moved(_)), "{fetched:?}");
    assert!(clones.apply(&turn, fetched).await.unwrap());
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
    let turn = clones.turn("team").await;
    let fetched = clones.fetch(&turn, url, None).await.unwrap();
    clones.apply(&turn, fetched).await.unwrap();
    let release = BranchName::from("release");
    let fetched = clones.fetch(&turn, url, Some(&release)).await.unwrap();
    assert!(matches!(fetched, Fetched::Cloned(_)), "{fetched:?}");
    clones.apply(&turn, fetched).await.unwrap();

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
    let turn = clones.turn("team").await;
    let missing = root.path().join("missing");
    let url = missing.to_str().unwrap();
    assert!(clones.fetch(&turn, url, None).await.is_err());
    let left: Vec<_> = fs::read_dir(root.path().join("sources")).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Fetch the source `name` of `url` in its turn and put what came in place.
async fn fetch_in_turn(clones: &Clones, name: &str, url: &str) -> Result<bool> {
    let turn = clones.turn(name).await;
    let fetched = clones.fetch(&turn, url, None).await?;
    clones.apply(&turn, fetched).await
}

#[tokio::test]
async fn overlapping_first_fetches_of_a_source_both_succeed() {
    let root = tempfile::tempdir().unwrap();
    let remote = repository(root.path(), "remote");
    let url = remote.to_str().unwrap();
    let clones = Clones::new(root.path().join("sources"));
    let (first, second) = tokio::join!(
        fetch_in_turn(&clones, "team", url),
        fetch_in_turn(&clones, "team", url),
    );
    assert!(first.unwrap(), "the first fetch cloned nothing");
    assert!(!second.unwrap(), "the second fetch cloned again");
    assert!(
        source_clone::is_clone_of(&clones.path("team"), url, None)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn a_staged_clone_of_a_kept_source_is_no_removal() {
    let root = tempfile::tempdir().unwrap();
    let clones = Clones::new(root.path().join("sources"));
    fs::create_dir_all(clones.staged("team")).unwrap();
    fs::create_dir_all(clones.staged("gone")).unwrap();
    let removals = clones
        .removals(&BTreeSet::from(["team".to_owned()]))
        .unwrap();
    clones.remove(removals).unwrap();
    assert!(
        clones.staged("team").exists(),
        "a fetch's staged clone went"
    );
    assert!(!clones.staged("gone").exists());
}
