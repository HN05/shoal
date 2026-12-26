use super::*;
use shoal_core::test_support::{
    native_cloning,
    subvolumes::{Call, FakeSubvolumes},
};

pub(super) fn set_time(path: &Path, seconds: u64) {
    fs::File::open(path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
}

pub(super) fn time(path: &Path) -> u64 {
    fs::metadata(path)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// How these tests copy output trees: Shoal's clone where the filesystem
/// clones natively, otherwise a plain copy that keeps times, so snapshot
/// application and rollback run on every filesystem.
fn copier(root: &Path) -> impl AsyncFn(&Path, &Path) -> Result<()> {
    let native = native_cloning(root);
    async move |source: &Path, destination: &Path| {
        if native {
            clone_tree(source, destination).await
        } else {
            copy(source, destination).await
        }
    }
}

/// Fills an existing directory as [`clone_tree`] does.
pub(super) async fn copy(source: &Path, destination: &Path) -> Result<()> {
    let source = match destination.is_dir() {
        true => source.join("."),
        false => source.to_owned(),
    };
    let status = tokio::process::Command::new("cp")
        .args(["-pPR", "--"])
        .arg(&source)
        .arg(destination)
        .status()
        .await?;
    anyhow::ensure!(status.success(), "copy {} failed", source.display());
    Ok(())
}

pub(super) fn snapshotting(volumes: &FakeSubvolumes) -> impl AsyncFn(&Path, &Path) -> Result<()> {
    async move |source: &Path, destination: &Path| {
        if volumes.is_root(source) && volumes.snapshot(source, destination).is_ok() {
            return Ok(());
        }
        copy(source, destination).await
    }
}

async fn freeze(
    copy: &impl AsyncFn(&Path, &Path) -> Result<()>,
    layout: &Layout,
    commit: &str,
    paths: &[String],
    files: Vec<String>,
) -> Result<()> {
    freeze_with(copy, &Btrfs, layout, commit, paths, files).await
}

pub(super) async fn freeze_with(
    copy: &impl AsyncFn(&Path, &Path) -> Result<()>,
    volumes: &impl Subvolumes,
    layout: &Layout,
    commit: &str,
    paths: &[String],
    files: Vec<String>,
) -> Result<()> {
    let staged = Snapshot::stage_with(copy, volumes, layout, &outputs(paths)).await?;
    let files = TrackedFiles {
        unmodified: files,
        modified: Vec::new(),
    };
    staged.install(
        layout,
        (at(commit, settings()), Toolchains::new()),
        files,
        &[],
    )?;
    layout.remove_retired()
}

pub(super) fn outputs(paths: &[String]) -> build::Outputs {
    build::Outputs {
        paths: paths.to_vec(),
        private: false,
    }
}

/// A build at `commit` under `settings` that needed no other cache.
pub(super) fn at(commit: &str, settings: Settings) -> state::Build {
    state::Build {
        commit: commit.into(),
        settings,
        needed: Default::default(),
    }
}

pub(super) fn settings() -> Settings {
    Settings {
        build: build::Build::Preset(shoal_core::presets::Preset::Cargo),
        outputs: outputs(&["target".into()]),
        tracks_env: true,
        environment: [("CARGO_BUILD_JOBS".into(), "6".into())].into(),
        image: None,
    }
}

pub(super) fn built(root: &Path, files: &[&str]) -> Layout {
    let layout = Layout::new(root, &"repo".into(), "target");
    layout.claim().unwrap();
    for file in files {
        let path = layout.worktree().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, file).unwrap();
    }
    layout
}

#[tokio::test]
async fn a_plain_output_becomes_a_subvolume_that_later_freezes_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let layout = built(root.path(), &["target/app"]);
    let volumes = FakeSubvolumes::default();
    let copy = snapshotting(&volumes);
    let paths = vec!["target".to_owned()];
    freeze_with(&copy, &volumes, &layout, "c1", &paths, Vec::new())
        .await
        .unwrap();

    let output = layout.worktree().join("target");
    let staged = layout.staging().join(OUTPUTS).join("target");
    let probe = layout.subvolume_probe();
    assert_eq!(
        volumes.calls(),
        [
            Call::Create(probe.clone()),
            Call::Destroy(probe),
            Call::Create(staged.clone()),
            Call::Snapshot(staged.clone(), output.clone()),
        ]
    );
    assert!(volumes.is_root(&output));
    assert_eq!(
        fs::read_to_string(output.join("app")).unwrap(),
        "target/app"
    );
    let frozen = layout.snapshot().join(OUTPUTS).join("target/app");
    assert_eq!(fs::read_to_string(frozen).unwrap(), "target/app");
    assert!(!layout.converted().exists());

    freeze_with(&copy, &volumes, &layout, "c2", &paths, Vec::new())
        .await
        .unwrap();
    assert_eq!(volumes.calls()[4..], [Call::Snapshot(output, staged)]);
}

#[tokio::test]
async fn a_failed_conversion_keeps_the_plain_output_and_copies_it() {
    let root = tempfile::tempdir().unwrap();
    let layout = built(root.path(), &["target/app"]);
    let volumes = FakeSubvolumes::failing_snapshots();
    let paths = vec!["target".to_owned()];
    freeze_with(
        &snapshotting(&volumes),
        &volumes,
        &layout,
        "c1",
        &paths,
        Vec::new(),
    )
    .await
    .unwrap();

    let output = layout.worktree().join("target");
    assert!(!volumes.is_root(&output));
    assert_eq!(
        fs::read_to_string(output.join("app")).unwrap(),
        "target/app"
    );
    let frozen = layout.snapshot().join(OUTPUTS).join("target/app");
    assert_eq!(fs::read_to_string(frozen).unwrap(), "target/app");
    assert!(!layout.converted().exists());
}

#[tokio::test]
async fn outputs_stay_plain_where_the_probe_cannot_make_a_subvolume() {
    let root = tempfile::tempdir().unwrap();
    let layout = built(root.path(), &["target/app", "web/node_modules/lib"]);
    let volumes = FakeSubvolumes::unsupported();
    let paths = vec!["target".to_owned(), "web/node_modules".to_owned()];
    freeze_with(
        &snapshotting(&volumes),
        &volumes,
        &layout,
        "c1",
        &paths,
        Vec::new(),
    )
    .await
    .unwrap();

    assert_eq!(volumes.calls(), [Call::Create(layout.subvolume_probe())]);
    let frozen = layout.snapshot().join(OUTPUTS);
    let lib = fs::read_to_string(frozen.join("web/node_modules/lib")).unwrap();
    assert_eq!(lib, "web/node_modules/lib");
}

#[tokio::test]
async fn an_output_reached_through_a_symlink_is_never_converted() {
    let root = tempfile::tempdir().unwrap();
    let layout = built(root.path(), &[]);
    let outside = root.path().join("outside");
    fs::create_dir_all(outside.join("node_modules")).unwrap();
    fs::write(outside.join("node_modules/lib"), "lib").unwrap();
    fs::create_dir_all(layout.worktree()).unwrap();
    std::os::unix::fs::symlink(&outside, layout.worktree().join("web")).unwrap();
    let volumes = FakeSubvolumes::default();
    let paths = vec!["web/node_modules".to_owned()];
    freeze_with(
        &snapshotting(&volumes),
        &volumes,
        &layout,
        "c1",
        &paths,
        Vec::new(),
    )
    .await
    .unwrap();

    assert!(volumes.calls().is_empty());
    assert!(!volumes.is_root(&outside.join("node_modules")));
    assert_eq!(
        fs::read_to_string(outside.join("node_modules/lib")).unwrap(),
        "lib"
    );
}

/// The real ioctls, where the temporary directory is on btrfs.
#[tokio::test]
async fn on_btrfs_each_copy_after_the_first_freeze_is_a_snapshot() {
    let root = tempfile::tempdir().unwrap();
    if !subvolume::removable_at(&Btrfs, &root.path().join("probe")) {
        return;
    }
    let layout = built(root.path(), &["target/app"]);
    let paths = vec!["target".to_owned()];
    freeze(&clone_tree, &layout, "c1", &paths, Vec::new())
        .await
        .unwrap();
    assert!(Btrfs.is_root(&layout.worktree().join("target")));
    let snapshot = Snapshot::open(&layout).unwrap().unwrap();
    snapshot.refill_spare(&layout).await.unwrap();
    assert!(Btrfs.is_root(&layout.spare().join("target")));

    let (taker, cloner) = (root.path().join("taker"), root.path().join("cloner"));
    fs::create_dir_all(&taker).unwrap();
    fs::create_dir_all(&cloner).unwrap();
    assert!(
        snapshot
            .take_spare(&layout, &taker, &paths)
            .unwrap()
            .is_some()
    );
    snapshot.clone_outputs(&cloner, &paths, None).await.unwrap();
    for workspace in [&taker, &cloner] {
        assert!(Btrfs.is_root(&workspace.join("target")));
        let app = fs::read_to_string(workspace.join("target/app")).unwrap();
        assert_eq!(app, "target/app");
    }

    snapshot.refill_spare(&layout).await.unwrap();
    freeze(&clone_tree, &layout, "c2", &paths, Vec::new())
        .await
        .unwrap();
    assert!(Btrfs.is_root(&layout.snapshot().join(OUTPUTS).join("target")));
    layout.destroy_worktree_outputs();
    fs::remove_dir_all(layout.worktree()).unwrap();
    layout.remove_owned().unwrap();
    assert!(!layout.root().exists());
}

#[tokio::test]
async fn snapshots_clone_natively_or_not_at_all() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into(), "target");
    layout.claim().unwrap();
    fs::create_dir_all(layout.worktree().join("out")).unwrap();
    fs::write(layout.worktree().join("out/built"), "built").unwrap();
    let paths = vec!["out".to_owned()];
    let frozen = freeze(&clone_tree, &layout, "c1", &paths, Vec::new()).await;
    if !native_cloning(root.path()) {
        // Copying would cost the disk space cloning saves.
        assert!(frozen.is_err());
        assert!(Snapshot::open(&layout).unwrap().is_none());
        return;
    }
    frozen.unwrap();
    let workspace = root.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let snapshot = Snapshot::open(&layout).unwrap().unwrap();
    let cloned = snapshot
        .clone_outputs(&workspace, &paths, None)
        .await
        .unwrap();
    assert_eq!(cloned.paths, ["out"]);
    assert_eq!(
        fs::read_to_string(workspace.join("out/built")).unwrap(),
        "built"
    );
}

#[tokio::test]
async fn new_worktrees_get_the_outputs_and_the_times_of_unchanged_files() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into(), "target");
    layout.claim().unwrap();
    let seed = layout.worktree();
    fs::create_dir_all(seed.join("src")).unwrap();
    fs::create_dir_all(seed.join("configs/packaged")).unwrap();
    fs::create_dir_all(seed.join("target/debug")).unwrap();
    for file in [
        "src/same.rs",
        "src/changed.rs",
        "src/modified.rs",
        "configs/packaged/default.toml",
    ] {
        fs::write(seed.join(file), "seed").unwrap();
        set_time(&seed.join(file), 1_000);
    }
    for directory in ["src", "configs", "configs/packaged"] {
        set_time(&seed.join(directory), 1_500);
    }
    fs::write(seed.join("target/debug/app"), "binary").unwrap();
    set_time(&seed.join("target/debug/app"), 2_000);
    let copy = copier(root.path());
    let files = TrackedFiles {
        unmodified: vec![
            "src/same.rs".into(),
            "src/changed.rs".into(),
            "configs/packaged/default.toml".into(),
        ],
        modified: vec!["src/modified.rs".into()],
    };
    let paths = vec!["target".to_owned(), "missing".to_owned()];
    let staged = Snapshot::stage_with(&copy, &Btrfs, &layout, &outputs(&paths))
        .await
        .unwrap();
    let built = (at("c1", settings()), Toolchains::new());
    staged.install(&layout, built, files, &[]).unwrap();
    // A rebuild in the seed worktree does not reach the snapshot.
    fs::write(seed.join("target/debug/app"), "rebuilding").unwrap();

    let workspace = root.path().join("workspace");
    fs::create_dir_all(workspace.join("src")).unwrap();
    fs::create_dir_all(workspace.join("configs/packaged")).unwrap();
    for file in [
        "src/same.rs",
        "src/changed.rs",
        "src/modified.rs",
        "configs/packaged/default.toml",
    ] {
        fs::write(workspace.join(file), "checkout").unwrap();
        set_time(&workspace.join(file), 1_800);
    }
    // The checkout predates the seed build's outputs.
    for directory in ["src", "configs", "configs/packaged"] {
        set_time(&workspace.join(directory), 1_800);
    }
    // Read-only tracked files still take the seed's time.
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(
        workspace.join("src/same.rs"),
        fs::Permissions::from_mode(0o444),
    )
    .unwrap();
    let snapshot = Snapshot::open(&layout).unwrap().unwrap();
    assert_eq!(snapshot.commit, "c1");
    let cloned = snapshot
        .clone_outputs_with(&copy, &workspace, &paths, None)
        .await
        .unwrap();
    assert_eq!(cloned.paths, ["target"]);
    assert_eq!(
        fs::read_to_string(workspace.join("target/debug/app")).unwrap(),
        "binary"
    );
    assert_eq!(time(&workspace.join("target/debug/app")), 2_000);
    let changed = HashSet::from(["src/changed.rs".to_owned()]);
    date_new_worktree(&workspace, &[(&snapshot, &changed)]).unwrap();
    assert_eq!(time(&workspace.join("src/same.rs")), 1_000);
    // Files the commit changed or the build modified are newer than the
    // outputs, so a build tool rebuilds what they feed.
    for file in ["src/changed.rs", "src/modified.rs"] {
        let file_time = time(&workspace.join(file));
        assert!(file_time > 2_000, "{file}: {file_time}");
    }
    // A directory holding a changed path is newer than the outputs too, so a
    // build tool watching it, as Cargo's `rerun-if-changed` can, sees the
    // change.
    let directory_time = time(&workspace.join("src"));
    assert!(directory_time > 2_000, "{directory_time}");
    assert_eq!(time(&workspace.join("configs")), 1_500);
    assert_eq!(time(&workspace.join("configs/packaged")), 1_500);
    // Existing outputs are never replaced.
    assert!(
        snapshot
            .clone_outputs_with(&copy, &workspace, &paths, None)
            .await
            .unwrap()
            .is_empty()
    );

    freeze(&copy, &layout, "c2", &paths, Vec::new())
        .await
        .unwrap();
    let snapshot = Snapshot::open(&layout).unwrap().unwrap();
    assert_eq!(snapshot.commit, "c2");
    assert!(!layout.staging().exists() && !layout.retired().exists());
}

#[test]
fn no_snapshot_before_the_first_build() {
    let root = tempfile::tempdir().unwrap();
    assert!(
        Snapshot::open(&Layout::new(root.path(), &"repo".into(), "target"))
            .unwrap()
            .is_none()
    );
}

#[test]
fn removal_keeps_what_shoal_did_not_put_beside_the_seed() {
    let root = tempfile::tempdir().unwrap();
    let seeds = SeedDir::new(root.path(), &"repo".into());
    let layout = seeds.layout("target");
    layout.claim().unwrap();
    fs::create_dir_all(layout.snapshot().join(OUTPUTS)).unwrap();
    fs::write(layout.log(), "log").unwrap();
    fs::write(layout.root().join("notes"), "mine").unwrap();
    seeds.remove_owned().unwrap();
    assert!(!layout.snapshot().exists() && !layout.log().exists());
    assert!(layout.root().join("notes").exists());
    // What is left is no longer Shoal's.
    assert!(layout.ensure_owned().is_err());
    fs::remove_dir_all(seeds.root()).unwrap();
    layout.claim().unwrap();
    seeds.remove_owned().unwrap();
    assert!(!seeds.root().exists());
    seeds.remove_owned().unwrap();
}

#[test]
fn removal_takes_each_cache_s_seed_and_the_seed_of_earlier_releases() {
    let root = tempfile::tempdir().unwrap();
    let seeds = SeedDir::new(root.path(), &"repo".into());
    for cache in ["target", "node"] {
        let layout = seeds.layout(cache);
        layout.claim().unwrap();
        fs::create_dir_all(layout.snapshot().join(OUTPUTS)).unwrap();
    }
    let earlier = seeds.earlier();
    fs::create_dir_all(earlier.snapshot().join(OUTPUTS)).unwrap();
    fs::write(earlier.log(), "log").unwrap();
    let layouts = seeds.layouts().unwrap();
    let caches: Vec<_> = layouts.iter().map(Layout::cache).collect();
    assert_eq!(caches, [Some("node"), Some("target"), None]);
    seeds.remove_owned().unwrap();
    assert!(!seeds.root().exists());
}

#[test]
fn a_symlinked_seed_directory_is_left_alone() {
    let root = tempfile::tempdir().unwrap();
    let elsewhere = root.path().join("elsewhere");
    fs::create_dir_all(elsewhere.join("caches/target/snapshot")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, root.path().join(".seed")).unwrap();
    let layout = Layout::new(root.path(), &"repo".into(), "target");
    assert!(layout.remove_owned().is_err());
    assert!(layout.claim().is_err());
    assert!(elsewhere.join("caches/target/snapshot").exists());
    // Another repository's seed directory is not this one's either.
    fs::remove_file(root.path().join(".seed")).unwrap();
    Layout::new(root.path(), &"other".into(), "target")
        .claim()
        .unwrap();
    assert!(layout.claim().is_err() && layout.remove_owned().is_err());
}

#[tokio::test]
async fn a_failed_clone_leaves_no_outputs_behind() {
    let root = tempfile::tempdir().unwrap();
    let copy = copier(root.path());
    let layout = Layout::new(root.path(), &"repo".into(), "target");
    layout.claim().unwrap();
    for path in ["first", "second"] {
        fs::create_dir_all(layout.worktree().join(path)).unwrap();
        fs::write(layout.worktree().join(path).join("built"), path).unwrap();
    }
    let paths = vec!["first".to_owned(), "second".to_owned()];
    freeze(&copy, &layout, "c1", &paths, Vec::new())
        .await
        .unwrap();
    // The second output disappears from the snapshot, so cloning it fails.
    fs::remove_dir_all(layout.snapshot().join(OUTPUTS).join("second")).unwrap();
    let workspace = root.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let snapshot = Snapshot::open(&layout).unwrap().unwrap();
    assert!(
        snapshot
            .clone_outputs_with(&copy, &workspace, &paths, None)
            .await
            .is_err()
    );
    assert!(!workspace.join("first").exists() && !workspace.join("second").exists());
}

#[tokio::test]
async fn a_clone_that_fails_partway_leaves_no_part_of_its_tree() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into(), "target");
    layout.claim().unwrap();
    fs::create_dir_all(layout.worktree().join("target")).unwrap();
    let paths = vec!["target".to_owned()];
    freeze(&copier(root.path()), &layout, "c1", &paths, Vec::new())
        .await
        .unwrap();
    let workspace = root.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    // As a full disk does: the build records arrive, the outputs never.
    let partial = async |_: &Path, destination: &Path| {
        fs::create_dir_all(destination.join(".fingerprint")).unwrap();
        anyhow::bail!("no space left on device")
    };
    let snapshot = Snapshot::open(&layout).unwrap().unwrap();
    assert!(
        snapshot
            .clone_outputs_with(&partial, &workspace, &paths, None)
            .await
            .is_err()
    );
    assert!(!workspace.join("target").exists());
}

#[tokio::test]
async fn outputs_never_pass_through_a_symlink() {
    let root = tempfile::tempdir().unwrap();
    let copy = copier(root.path());
    let layout = Layout::new(root.path(), &"repo".into(), "target");
    layout.claim().unwrap();
    fs::create_dir_all(layout.worktree().join("ios/build")).unwrap();
    let paths = vec!["ios/build".to_owned()];
    freeze(&copy, &layout, "c1", &paths, Vec::new())
        .await
        .unwrap();
    let workspace = root.path().join("workspace");
    let outside = root.path().join("outside");
    fs::create_dir_all(&workspace).unwrap();
    fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, workspace.join("ios")).unwrap();
    let snapshot = Snapshot::open(&layout).unwrap().unwrap();
    assert!(
        snapshot
            .clone_outputs_with(&copy, &workspace, &paths, None)
            .await
            .is_err()
    );
    // Nor does the spare, which stays for another worktree.
    snapshot.refill_spare_with(&copy, &layout).await.unwrap();
    let taken = snapshot.take_spare(&layout, &workspace, &paths).unwrap();
    assert!(taken.is_none() && layout.has_spare());
    assert!(!outside.join("build").exists());
}

#[tokio::test]
async fn a_new_worktree_takes_the_spare_instead_of_cloning() {
    let root = tempfile::tempdir().unwrap();
    let copy = copier(root.path());
    let layout = Layout::new(root.path(), &"repo".into(), "target");
    layout.claim().unwrap();
    fs::create_dir_all(layout.worktree().join("ios/build")).unwrap();
    fs::write(layout.worktree().join("ios/build/app"), "binary").unwrap();
    set_time(&layout.worktree().join("ios/build/app"), 2_000);
    let paths = vec!["ios/build".to_owned()];
    freeze(&copy, &layout, "c1", &paths, Vec::new())
        .await
        .unwrap();
    let snapshot = Snapshot::open(&layout).unwrap().unwrap();
    assert!(snapshot.refill_spare_with(&copy, &layout).await.unwrap());
    assert!(!snapshot.refill_spare_with(&copy, &layout).await.unwrap());

    // A worktree that has an output already clones the rest.
    let built = root.path().join("built");
    fs::create_dir_all(built.join("ios/build")).unwrap();
    let taken = snapshot.take_spare(&layout, &built, &paths).unwrap();
    assert!(taken.is_none() && layout.has_spare());

    let workspace = root.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let taken = snapshot.take_spare(&layout, &workspace, &paths).unwrap();
    assert_eq!(taken.as_deref(), Some(paths.as_slice()));
    let app = workspace.join("ios/build/app");
    assert_eq!(fs::read_to_string(&app).unwrap(), "binary");
    assert_eq!(time(&app), 2_000);
    // The snapshot keeps its outputs for clones and later spares.
    assert!(!layout.has_spare() && !layout.spare_taken().exists());
    let next = root.path().join("next");
    fs::create_dir_all(&next).unwrap();
    assert!(
        snapshot
            .take_spare(&layout, &next, &paths)
            .unwrap()
            .is_none()
    );
    assert!(snapshot.refill_spare_with(&copy, &layout).await.unwrap());

    // A new snapshot retires the spare of the one it replaces.
    freeze(&copy, &layout, "c2", &paths, Vec::new())
        .await
        .unwrap();
    assert!(!layout.has_spare());
}

#[test]
fn a_manifest_keeps_the_settings_and_toolchains_of_its_build() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into(), "target");
    fs::create_dir_all(layout.snapshot()).unwrap();
    let toolchains =
        Toolchains::from([(shoal_core::presets::Preset::Cargo, "rustc 1.100\n".into())]);
    let recorded = Snapshot {
        commit: "c1".into(),
        settings: settings(),
        toolchains,
        needed: Default::default(),
        paths: vec!["target".into()],
        private: false,
        times: Vec::new(),
        modified: Vec::new(),
        dir: layout.snapshot(),
    };
    let text = serde_json::to_vec(&recorded).unwrap();
    fs::write(layout.snapshot().join(MANIFEST), text).unwrap();
    let read = Snapshot::open(&layout).unwrap().unwrap();
    assert_eq!(read.settings, recorded.settings);
    assert_eq!(read.toolchains, recorded.toolchains);
}

#[test]
fn a_manifest_of_an_earlier_shape_counts_as_no_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into(), "target");
    fs::create_dir_all(layout.snapshot()).unwrap();
    fs::write(
        layout.snapshot().join("manifest.json"),
        r#"{"commit":"c1","settings":"s","paths":[],"times":[]}"#,
    )
    .unwrap();
    assert!(Snapshot::open(&layout).unwrap().is_none());
}

#[tokio::test]
async fn a_copy_cache_s_private_directory_reaches_each_new_worktree_once() {
    let root = tempfile::tempdir().unwrap();
    let copy = copier(root.path());
    let layout = Layout::new(root.path(), &"repo".into(), "frontend");
    layout.claim().unwrap();
    let warmed = layout.private().join("frontend");
    fs::create_dir_all(&warmed).unwrap();
    fs::write(warmed.join("entry"), "warmed").unwrap();
    fs::create_dir_all(layout.worktree().join("node_modules")).unwrap();
    let kept = build::Outputs {
        paths: vec!["node_modules".into()],
        private: true,
    };
    let install = async |layout: &Layout, kept: &build::Outputs| {
        let staged = Snapshot::stage_with(&copy, &Btrfs, layout, kept)
            .await
            .unwrap();
        let files = TrackedFiles {
            unmodified: Vec::new(),
            modified: Vec::new(),
        };
        let built = (at("c1", settings()), Toolchains::new());
        staged.install(layout, built, files, &[]).unwrap();
    };
    install(&layout, &kept).await;
    // Warming again does not reach the snapshot.
    fs::write(warmed.join("entry"), "rewarming").unwrap();

    let snapshot = Snapshot::open(&layout).unwrap().unwrap();
    let workspace = root.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let private = root.path().join(".caches/private/w1/frontend");
    let clone = async |private: &Path| {
        (snapshot.clone_outputs_with(&copy, &workspace, &kept.paths, Some(private)))
            .await
            .unwrap()
    };
    let cloned = clone(&private).await;
    let expected = Cloned {
        paths: vec!["node_modules".into()],
        private: true,
    };
    assert_eq!(cloned, expected);
    assert_eq!(fs::read_to_string(private.join("entry")).unwrap(), "warmed");
    // The worktree's own writes stay its own through another preparation.
    fs::write(private.join("entry"), "mine").unwrap();
    assert!(clone(&private).await.is_empty());
    assert_eq!(fs::read_to_string(private.join("entry")).unwrap(), "mine");

    // A shared cache's snapshot keeps no private directory.
    let shared = Layout::new(root.path(), &"repo".into(), "go");
    shared.claim().unwrap();
    fs::create_dir_all(shared.private().join("go")).unwrap();
    install(&shared, &build::Outputs::default()).await;
    let snapshot = Snapshot::open(&shared).unwrap().unwrap();
    let target = root.path().join("elsewhere/go");
    let cloned = (snapshot.clone_outputs_with(&copy, &workspace, &[], Some(&target)))
        .await
        .unwrap();
    assert!(cloned.is_empty() && !target.exists());
}

#[tokio::test]
async fn a_worktree_taking_several_snapshots_is_dated_for_every_one() {
    let root = tempfile::tempdir().unwrap();
    let copy = copier(root.path());
    let freeze_at = async |cache: &str, output: &str, files: &[(&str, u64)]| {
        let layout = Layout::new(root.path(), &"repo".into(), cache);
        layout.claim().unwrap();
        let seed = layout.worktree();
        fs::create_dir_all(seed.join(output)).unwrap();
        for (file, seconds) in files {
            let path = seed.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "seed").unwrap();
            set_time(&path, *seconds);
        }
        let tracked = files.iter().map(|(file, _)| (*file).to_owned()).collect();
        freeze(&copy, &layout, "c1", &[output.to_owned()], tracked)
            .await
            .unwrap();
        Snapshot::open(&layout).unwrap().unwrap()
    };
    let target = freeze_at(
        "target",
        "target",
        &[("src/a.rs", 1_000), ("src/b.rs", 1_200)],
    )
    .await;
    let node = freeze_at(
        "node",
        "node_modules",
        &[("src/b.rs", 1_100), ("package.json", 900)],
    )
    .await;
    let workspace = root.path().join("workspace");
    for file in ["src/a.rs", "src/b.rs", "package.json"] {
        let path = workspace.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "checkout").unwrap();
        set_time(&path, 1_800);
    }
    // The node snapshot's commit predates a change to src/a.rs.
    let changed = HashSet::from(["src/a.rs".to_owned()]);
    date_new_worktree(&workspace, &[(&target, &HashSet::new()), (&node, &changed)]).unwrap();
    let a = time(&workspace.join("src/a.rs"));
    assert!(a > 1_800, "a file stale for one snapshot is newer: {a}");
    assert_eq!(
        time(&workspace.join("src/b.rs")),
        1_100,
        "the earliest time"
    );
    assert_eq!(time(&workspace.join("package.json")), 900);
}
