use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::EarlierReviewRuns;
use shoal_core::shoal_dirs::{Contents, ShoalDir};

#[tokio::test]
async fn shoals_review_runs_go_with_their_closed_checkouts() {
    let root = tempfile::tempdir().unwrap();
    let id = "repo".into();
    let dir = ShoalDir::new(root.path(), &id, Contents::ReviewRuns);
    dir.create().unwrap();
    let checkout = dir.root().join("run").join("checkout");
    fs::create_dir_all(checkout.join("closed")).unwrap();
    fs::set_permissions(&checkout, fs::Permissions::from_mode(0o500)).unwrap();
    let runs = EarlierReviewRuns::of(root.path(), &id).unwrap();
    runs.expect("Shoal's .reviews is planned")
        .delete()
        .await
        .unwrap();
    assert!(!dir.root().exists());
}

#[test]
fn a_reviews_directory_shoal_did_not_create_stays() {
    let root = tempfile::tempdir().unwrap();
    let id = "repo".into();
    fs::create_dir_all(root.path().join(".reviews/notes")).unwrap();
    let runs = EarlierReviewRuns::of(root.path(), &id).unwrap();
    assert!(runs.is_none());
}
