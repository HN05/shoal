use super::*;
use crate::test_support::{git, repository};

fn old_blob(repo: &Path, file: &str) -> String {
    fs::write(repo.join(file), file).unwrap();
    let blob = git(repo, &["hash-object", "-w", file]).trim().to_owned();
    let path = repo.join(".git/objects").join(&blob[..2]).join(&blob[2..]);
    fs::File::open(path)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH)
        .unwrap();
    blob
}

#[tokio::test]
async fn ref_and_index_updates_protect_old_candidates_during_a_scan() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    git(&repo, &["config", "gc.pruneExpire", "now"]);
    let kept = old_blob(&repo, "saved");
    let indexed = old_blob(&repo, "indexed");
    let expired = old_blob(&repo, "expired");
    let scan = scan(&repo).await.unwrap().unwrap();
    assert_eq!(scan.candidates.len(), 3);
    git(&repo, &["update-ref", "refs/shoal/test", &kept]);
    git(
        &repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "100644",
            &indexed,
            "indexed",
        ],
    );
    let deletion = scan.recheck().await.unwrap();
    assert_eq!(
        deletion.candidates,
        HashSet::from([ObjectId::from_hex(expired.as_bytes()).unwrap()])
    );
}

#[tokio::test]
async fn changing_expiry_to_never_invalidates_a_scan() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    old_blob(&repo, "expired");
    let scan = scan(&repo).await.unwrap().unwrap();
    git(&repo, &["config", "gc.pruneExpire", "never"]);
    assert!(scan.recheck().await.is_err());
}

#[tokio::test]
async fn a_new_commit_reaching_an_old_blob_keeps_it_even_after_the_index_changes() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let saved = old_blob(&repo, "saved");
    let scan = scan(&repo).await.unwrap().unwrap();
    crate::test_support::commit(&repo, "saved");
    git(&repo, &["rm", "--cached", "saved"]);
    let deletion = scan.recheck().await.unwrap();
    assert!(
        !deletion
            .candidates
            .contains(&ObjectId::from_hex(saved.as_bytes()).unwrap()),
        "{:?}",
        deletion.candidates
    );
}

#[tokio::test]
async fn deletion_skips_a_loose_file_refreshed_since_the_scan() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let saved = old_blob(&repo, "saved");
    let scan = scan(&repo).await.unwrap().unwrap();
    let path = repo
        .join(".git/objects")
        .join(&saved[..2])
        .join(&saved[2..]);
    fs::File::open(&path)
        .unwrap()
        .set_modified(scan.started + std::time::Duration::from_secs(5))
        .unwrap();
    scan.recheck().await.unwrap().apply().unwrap();
    assert!(path.exists(), "{path:?}");
}
