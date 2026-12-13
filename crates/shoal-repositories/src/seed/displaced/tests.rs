use super::*;
use crate::seed::Snapshot;
use crate::seed::tests::{built, copy, freeze_with, set_time, snapshotting, time};
use shoal_core::test_support::subvolumes::{Call, FakeSubvolumes};
use shoal_protocol::cleanup::OutputOutcome;
use std::{collections::HashSet, sync::Arc};

#[tokio::test]
async fn reset_replaces_plain_outputs_and_dates_changed_sources_after_the_build() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let layout = built(
        temp.path(),
        &["target/app", "artifact.bin", "src/file", "src/same"],
    );
    let paths = vec!["target".to_owned(), "artifact.bin".to_owned()];
    for file in ["src/file", "src/same"] {
        set_time(&layout.worktree().join(file), 100);
    }
    freeze_with(
        &copy,
        &FakeSubvolumes::unsupported(),
        &layout,
        "c1",
        &paths,
        vec!["src/file".into(), "src/same".into()],
    )
    .await?;
    let snapshot = Snapshot::open(&layout)?.unwrap();
    let root = temp.path().join("workspace");
    fs::create_dir_all(root.join("target"))?;
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("target/old"), "old")?;
    for file in ["src/file", "src/same", "src/extra"] {
        fs::write(root.join(file), file)?;
        set_time(&root.join(file), 10);
    }
    set_time(&root.join("src"), 10);
    let staging = Staging::of(&layout);
    let destination = staging.prepare(&paths)?;
    snapshot
        .clone_outputs_with(&copy, &layout, &destination, &paths)
        .await?;
    Arc::new(snapshot)
        .install_reset(
            &root,
            HashSet::from(["src/file".into(), "src/extra".into()]),
            async || {
                staging.swap(&root, &paths)?;
                Ok(OutputOutcome::Reset { bytes: 0 })
            },
        )
        .await?;
    staging.purge().await?;
    assert_eq!(fs::read_to_string(root.join("target/app"))?, "target/app");
    assert_eq!(
        fs::read_to_string(root.join("artifact.bin"))?,
        "artifact.bin"
    );
    assert_eq!(fs::read_dir(&root)?.count(), 3);
    assert!(!root.join("target/old").exists());
    assert!(!staging.0.exists());
    assert_eq!(time(&root.join("src/same")), 100);
    for file in ["src/file", "src/extra", "src"] {
        let modified = time(&root.join(file));
        assert!(modified > 100, "{file} modified at {modified}");
    }
    Ok(())
}

#[tokio::test]
async fn purge_destroys_staged_subvolumes_and_displaced_outputs_after_interruption() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let layout = built(temp.path(), &["target/app"]);
    let volumes = FakeSubvolumes::default();
    let paths = vec!["target".to_owned()];
    let clone = snapshotting(&volumes);
    freeze_with(&clone, &volumes, &layout, "c1", &paths, Vec::new()).await?;
    let snapshot = Snapshot::open(&layout)?.unwrap();
    let stage = async |source: &Path, destination: &Path| {
        volumes.create(destination)?;
        copy(source, destination).await
    };
    let root = temp.path().join("workspace");
    fs::create_dir_all(root.join("target"))?;
    let staging = Staging::of(&layout);
    let destination = staging.prepare(&paths)?;
    snapshot
        .clone_outputs_with(&stage, &layout, &destination, &paths)
        .await?;
    staging.move_aside(&root, "target")?;
    Staging::of(&layout).remove(&volumes)?;
    let calls = volumes.calls();
    assert!(
        calls.contains(&Call::Destroy(destination.join("target"))),
        "{calls:?}"
    );
    assert!(!staging.0.exists());
    let destination = staging.prepare(&paths)?;
    snapshot
        .clone_outputs_with(&stage, &layout, &destination, &paths)
        .await?;
    staging.swap(&root, &paths)?;
    staging.remove(&volumes)?;
    assert_eq!(fs::read_to_string(root.join("target/app"))?, "target/app");
    Ok(())
}

#[tokio::test]
async fn partial_swap_leaves_changed_sources_newer_than_installed_artifacts() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let layout = built(temp.path(), &["target/app", "dist/app"]);
    let paths = vec!["target".into(), "dist".into()];
    set_time(&layout.worktree().join("target/app"), 100);
    freeze_with(
        &copy,
        &FakeSubvolumes::unsupported(),
        &layout,
        "c1",
        &paths,
        Vec::new(),
    )
    .await?;
    let snapshot = Snapshot::open(&layout)?.unwrap();
    let root = temp.path().join("workspace");
    fs::create_dir_all(root.join("dist"))?;
    fs::write(root.join("source"), "changed")?;
    set_time(&root.join("source"), 10);
    let staging = Staging::of(&layout);
    let destination = staging.prepare(&paths)?;
    snapshot
        .clone_outputs_with(&copy, &layout, &destination, &paths)
        .await?;
    fs::create_dir_all(staging.0.join("old/dist/occupied"))?;
    Arc::new(snapshot)
        .install_reset(&root, HashSet::from(["source".into()]), async || {
            staging.swap(&root, &paths)?;
            Ok(OutputOutcome::Reset { bytes: 0 })
        })
        .await
        .unwrap_err();
    staging.purge().await?;
    let source = time(&root.join("source"));
    let artifact = time(&root.join("target/app"));
    assert!(source > artifact, "source {source}, artifact {artifact}");
    Ok(())
}
