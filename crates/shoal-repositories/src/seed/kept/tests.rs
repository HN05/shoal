use std::path::{Path, PathBuf};

use super::{Older, delete_retired, retained};
use crate::seed::{
    Layout, Snapshot, Toolchains, TrackedFiles,
    tests::{built, copy, settings},
};

fn older(dir: &str, same_inputs: Option<bool>) -> Older {
    Older {
        dir: dir.into(),
        same_inputs,
    }
}

#[test]
fn a_new_snapshot_keeps_the_newest_two_whose_build_inputs_differ() {
    let older = [
        older("same", Some(true)),
        older("a", Some(false)),
        older("lost", None),
        older("b", Some(false)),
        older("c", Some(false)),
    ];
    assert_eq!(retained(&older), [PathBuf::from("a"), "b".into()]);
}

/// Freeze the seed worktree's `target` as the snapshot of `commit`,
/// keeping the older snapshots `keep` names by commit.
async fn freeze(layout: &Layout, commit: &str, keep: &[&str]) {
    let paths = ["target".to_owned()];
    let dirs: Vec<PathBuf> = (layout.snapshots().unwrap().into_iter())
        .filter(|snapshot| keep.contains(&snapshot.commit.as_str()))
        .map(|snapshot| snapshot.dir)
        .collect();
    let staged = Snapshot::stage_with(&copy, &crate::seed::Btrfs, layout, &paths)
        .await
        .unwrap();
    let built = (commit.into(), settings(), Toolchains::new());
    staged
        .install(layout, built, TrackedFiles::default(), &dirs)
        .unwrap();
    layout.remove_retired().unwrap();
}

fn commits(layout: &Layout) -> Vec<String> {
    (layout.snapshots().unwrap().into_iter())
        .map(|snapshot| snapshot.commit.to_string())
        .collect()
}

#[tokio::test]
async fn kept_snapshots_follow_the_current_one_newest_first_until_retired() {
    let root = tempfile::tempdir().unwrap();
    let layout = built(root.path(), &["target/app"]);
    freeze(&layout, "c1", &[]).await;
    let current = layout.snapshots().unwrap().remove(0);
    assert!(current.refill_spare_with(&copy, &layout).await.unwrap());
    freeze(&layout, "c2", &["c1"]).await;
    let c1 = layout.snapshots().unwrap().remove(1);
    assert!(!c1.dir.join(crate::seed::SPARE).exists());
    freeze(&layout, "c3", &["c1", "c2"]).await;
    assert_eq!(commits(&layout), ["c3", "c2", "c1"]);
    let current = layout.snapshots().unwrap().remove(0);
    assert!(current.is_current(&layout));

    freeze(&layout, "c4", &["c2"]).await;
    assert_eq!(commits(&layout), ["c4", "c2"]);
    let kept = layout.kept();
    let left: Vec<_> = (std::fs::read_dir(&kept).unwrap())
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["1"], "{}", kept.display());

    let workspace = root.path().join("workspace");
    let c2 = layout.snapshots().unwrap().remove(1);
    let cloned = (c2.clone_outputs_with(&copy, &workspace, &["target".into()])).await;
    assert_eq!(cloned.unwrap(), ["target"]);
    assert!(Path::new(&workspace.join("target/app")).exists());

    layout.remove_owned().unwrap();
    assert!(!kept.exists());
}

/// Delete what disk cleanup finds of the kept snapshots on `device`,
/// returning whether it found any.
fn clean_up(layout: &Layout, device: u64) -> bool {
    let Some(cleanup) = layout.kept_cleanup_on(device).unwrap() else {
        return false;
    };
    delete_retired(&cleanup.retire().unwrap()).unwrap();
    true
}

#[tokio::test]
async fn disk_cleanup_deletes_only_the_kept_snapshots_on_its_filesystem() {
    use std::os::unix::fs::MetadataExt;
    let root = tempfile::tempdir().unwrap();
    let layout = built(root.path(), &["target/app"]);
    freeze(&layout, "c1", &[]).await;
    freeze(&layout, "c2", &["c1"]).await;
    let device = std::fs::metadata(layout.root()).unwrap().dev();
    assert!(!clean_up(&layout, device.wrapping_add(1)));
    assert_eq!(commits(&layout), ["c2", "c1"]);

    assert!(clean_up(&layout, device));
    assert_eq!(commits(&layout), ["c2"]);
    assert!(!clean_up(&layout, device));
}

#[test]
fn disk_cleanup_deletes_snapshots_an_interrupted_deletion_left_retired() {
    use std::os::unix::fs::MetadataExt;
    let root = tempfile::tempdir().unwrap();
    let layout = built(root.path(), &[]);
    let left = layout.kept().join("1.old");
    std::fs::create_dir_all(left.join("outputs")).unwrap();
    let device = std::fs::metadata(layout.root()).unwrap().dev();

    assert!(clean_up(&layout, device));

    assert!(!left.exists());
}

#[test]
fn disk_cleanup_leaves_kept_snapshots_in_a_seed_directory_shoal_did_not_create() {
    use std::os::unix::fs::MetadataExt;
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into());
    let device = std::fs::metadata(root.path()).unwrap().dev();
    assert!(
        layout.kept_cleanup_on(device).unwrap().is_none(),
        "no seed, nothing kept"
    );

    let kept = layout.root().join("kept/1");
    std::fs::create_dir_all(&kept).unwrap();
    let refused = layout.kept_cleanup_on(device).unwrap_err();

    assert!(
        format!("{refused:#}").contains("not a directory Shoal created"),
        "{refused:#}"
    );
    assert!(kept.exists());
}
