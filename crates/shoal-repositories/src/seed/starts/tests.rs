use shoal_daemon_base::seed_starts::SeedStart;
use std::{fs, path::Path};

use shoal_core::{
    config::presets::CARGO_TARGET_CACHE,
    test_support::{commit, git, native_cloning, repository},
};
use shoal_protocol::model::Repository;

use crate::{
    seed::{
        Layout, Snapshot, TrackedFiles,
        builds::{Plan, SeedPlan},
        image::Fetch,
        tests::{at, copy},
    },
    stand_in::Fixture,
};

pub(in crate::seed) async fn freeze_at(layout: &Layout, plan: &Plan, commit: &str) {
    let marker = layout.worktree().join("target/commit");
    fs::create_dir_all(marker.parent().unwrap()).unwrap();
    fs::write(&marker, commit).unwrap();
    let keep: Vec<_> = (layout.snapshots().unwrap().into_iter())
        .map(|snapshot| snapshot.dir)
        .collect();
    let staged = Snapshot::stage_with(&copy, &crate::seed::Btrfs, layout, &plan.settings.outputs)
        .await
        .unwrap();
    let built = (at(commit, plan.settings.clone()), Default::default());
    staged
        .install(layout, built, TrackedFiles::default(), &keep)
        .unwrap();
    layout.remove_retired().unwrap();
}

fn lock(checkout: &Path, content: &str) -> String {
    fs::write(checkout.join("Cargo.lock"), content).unwrap();
    commit(checkout, "Cargo.lock");
    git(checkout, &["rev-parse", "HEAD"]).trim().to_owned()
}

async fn started_from(fixture: &Fixture, repo: &Repository, name: &str, at: &str) -> String {
    let workspace = fixture.record_workspace(repo, name, None).await;
    git(&workspace.path, &["reset", "-q", "--hard", at]);
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    (repositories.apply_seed(
        daemon,
        repo,
        &workspace,
        &settings.unwrap(),
        SeedStart::AfterPendingBuild,
    ))
    .await;
    fs::read_to_string(workspace.path.join("target/commit")).unwrap()
}

#[tokio::test]
async fn a_worktree_starts_from_the_snapshot_that_has_its_build_inputs() {
    let fixture = Fixture::new().await;
    let checkout = repository(fixture.root.path(), "repo");
    fs::write(checkout.join(".shoal.toml"), "setup.presets = ['cargo']\n").unwrap();
    commit(&checkout, ".shoal.toml");
    let old = lock(&checkout, "v1\n");
    let repo = fixture.register(checkout.display()).await;
    let layout = Layout::of(&repo, CARGO_TARGET_CACHE);
    if !native_cloning(fixture.root.path()) {
        return;
    }
    layout.claim().unwrap();
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let plan = (repositories.seed_plan(daemon, &repo, &layout, Fetch::Local)).await;
    let SeedPlan::Build(plan) = plan.unwrap() else {
        panic!("the repository builds a seed on the host");
    };
    freeze_at(&layout, &plan, &old).await;
    fs::write(checkout.join("src.rs"), "fn main() {}\n").unwrap();
    commit(&checkout, "src.rs");
    let new = lock(&checkout, "v2\n");
    freeze_at(&layout, &plan, &new).await;

    assert_eq!(started_from(&fixture, &repo, "old", &old).await, old);
    assert_eq!(started_from(&fixture, &repo, "new", &new).await, new);
}

fn modified(path: &Path) -> std::time::SystemTime {
    fs::symlink_metadata(path).unwrap().modified().unwrap()
}

#[tokio::test]
async fn unsaved_changes_are_newer_than_the_outputs_a_worktree_starts_with() {
    let fixture = Fixture::new().await;
    let checkout = repository(fixture.root.path(), "repo");
    fs::write(checkout.join(".shoal.toml"), "setup.presets = ['cargo']\n").unwrap();
    commit(&checkout, ".shoal.toml");
    for file in ["src/lib.rs", "gone/old.rs", "same/kept.rs"] {
        fs::create_dir_all(checkout.join(file).parent().unwrap()).unwrap();
        fs::write(checkout.join(file), "committed\n").unwrap();
        commit(&checkout, file);
    }
    let built = git(&checkout, &["rev-parse", "HEAD"]).trim().to_owned();
    let repo = fixture.register(checkout.display()).await;
    let layout = Layout::of(&repo, CARGO_TARGET_CACHE);
    if !native_cloning(fixture.root.path()) {
        return;
    }
    layout.claim().unwrap();
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let plan = (repositories.seed_plan(daemon, &repo, &layout, Fetch::Local)).await;
    let SeedPlan::Build(plan) = plan.unwrap() else {
        panic!("the repository builds a seed on the host");
    };
    freeze_at(&layout, &plan, &built).await;

    let workspace = fixture.record_workspace(&repo, "restored", None).await;
    let root = &workspace.path;
    git(root, &["reset", "-q", "--hard", &built]);
    // Unsaved files arrive before the outputs, as a restore writes them.
    fs::write(root.join("src/lib.rs"), "edited\n").unwrap();
    fs::remove_file(root.join("gone/old.rs")).unwrap();
    fs::create_dir_all(root.join("extra")).unwrap();
    fs::write(root.join("extra/new.rs"), "untracked\n").unwrap();
    let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000);
    for path in ["src/lib.rs", "src", "gone", "extra/new.rs", "extra", "same"] {
        fs::File::open(root.join(path))
            .unwrap()
            .set_modified(old)
            .unwrap();
    }
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    (repositories.apply_seed(
        daemon,
        &repo,
        &workspace,
        &settings.unwrap(),
        SeedStart::AtOnce,
    ))
    .await;

    let output = modified(&root.join("target/commit"));
    for path in ["src/lib.rs", "src", "gone", "extra/new.rs", "extra"] {
        assert!(modified(&root.join(path)) > output, "{path}");
    }
    assert_eq!(modified(&root.join("same")), old);
}

#[tokio::test]
async fn a_worktree_whose_symlink_changed_starts_without_the_seed() {
    let fixture = Fixture::new().await;
    let checkout = repository(fixture.root.path(), "repo");
    fs::write(checkout.join(".shoal.toml"), "setup.presets = ['cargo']\n").unwrap();
    commit(&checkout, ".shoal.toml");
    std::os::unix::fs::symlink("tracked", checkout.join("link")).unwrap();
    commit(&checkout, "link");
    let built = git(&checkout, &["rev-parse", "HEAD"]).trim().to_owned();
    let repo = fixture.register(checkout.display()).await;
    let layout = Layout::of(&repo, CARGO_TARGET_CACHE);
    if !native_cloning(fixture.root.path()) {
        return;
    }
    layout.claim().unwrap();
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let plan = (repositories.seed_plan(daemon, &repo, &layout, Fetch::Local)).await;
    let SeedPlan::Build(plan) = plan.unwrap() else {
        panic!("the repository builds a seed on the host");
    };
    freeze_at(&layout, &plan, &built).await;

    let workspace = fixture.record_workspace(&repo, "retargeted", None).await;
    let root = &workspace.path;
    git(root, &["reset", "-q", "--hard", &built]);
    fs::remove_file(root.join("link")).unwrap();
    std::os::unix::fs::symlink(".shoal.toml", root.join("link")).unwrap();
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    (repositories.apply_seed(
        daemon,
        &repo,
        &workspace,
        &settings.unwrap(),
        SeedStart::AtOnce,
    ))
    .await;

    assert!(root.join("target").symlink_metadata().is_err());
}

/// Installs a snapshot of `cache` at `commit` whose outputs `build` writes in
/// the seed worktree.
async fn freeze_cache(
    fixture: &Fixture,
    repo: &Repository,
    cache: &str,
    commit: &str,
    build: impl FnOnce(&Path),
) {
    let layout = Layout::of(repo, cache);
    layout.claim().unwrap();
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let plan = (repositories.seed_plan(daemon, repo, &layout, Fetch::Local)).await;
    let SeedPlan::Build(plan) = plan.unwrap() else {
        panic!("the repository warms {cache} on the host");
    };
    fs::create_dir_all(layout.worktree()).unwrap();
    build(&layout.worktree());
    let staged = Snapshot::stage_with(&copy, &crate::seed::Btrfs, &layout, &plan.settings.outputs)
        .await
        .unwrap();
    let built = (at(commit, plan.settings.clone()), Default::default());
    staged
        .install(&layout, built, TrackedFiles::default(), &[])
        .unwrap();
}

#[tokio::test]
async fn a_cache_s_outputs_are_no_change_for_the_caches_after_it() {
    let fixture = Fixture::new().await;
    let checkout = repository(fixture.root.path(), "repo");
    let config = "setup.caches = ['a', 'b']\n\
        [caches.a]\naccess = 'copy'\nwarm = ['true']\npaths = ['a']\n\
        [caches.b]\naccess = 'copy'\nwarm = ['true']\npaths = ['b']\n";
    fs::write(checkout.join(".shoal.toml"), config).unwrap();
    commit(&checkout, ".shoal.toml");
    let built = git(&checkout, &["rev-parse", "HEAD"]).trim().to_owned();
    let repo = fixture.register(checkout.display()).await;
    if !native_cloning(fixture.root.path()) {
        return;
    }
    // Neither output is ignored, and the first holds a symlink, which would
    // keep any cache whose changes included it from starting.
    freeze_cache(&fixture, &repo, "a", &built, |seed| {
        fs::create_dir_all(seed.join("a")).unwrap();
        fs::write(seed.join("a/built"), "a").unwrap();
        std::os::unix::fs::symlink("built", seed.join("a/link")).unwrap();
    })
    .await;
    freeze_cache(&fixture, &repo, "b", &built, |seed| {
        fs::create_dir_all(seed.join("b")).unwrap();
        fs::write(seed.join("b/built"), "b").unwrap();
    })
    .await;

    let workspace = fixture.record_workspace(&repo, "both", None).await;
    let root = &workspace.path;
    git(root, &["reset", "-q", "--hard", &built]);
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    (repositories.apply_seed(
        daemon,
        &repo,
        &workspace,
        &settings.unwrap(),
        SeedStart::AtOnce,
    ))
    .await;

    assert!(root.join("a/link").is_symlink());
    assert_eq!(fs::read_to_string(root.join("b/built")).unwrap(), "b");
}

#[tokio::test]
async fn cancelling_creation_takes_the_available_snapshot_without_waiting_for_a_new_one() {
    use crate::seed::state::{Progress, SeedKey};
    use shoal_core::test_support::stalls::guard;

    let fixture = Fixture::new().await;
    if !native_cloning(fixture.root.path()) {
        return;
    }
    let checkout = repository(fixture.root.path(), "repo");
    fs::write(checkout.join(".shoal.toml"), "setup.presets = ['cargo']\n").unwrap();
    commit(&checkout, ".shoal.toml");
    let old = lock(&checkout, "v1\n");
    let repo = fixture.register(checkout.display()).await;
    freeze_cache(&fixture, &repo, CARGO_TARGET_CACHE, &old, |seed| {
        fs::create_dir_all(seed.join("target")).unwrap();
        fs::write(seed.join("target/commit"), &old).unwrap();
    })
    .await;
    lock(&checkout, "v2\n");
    let workspace = fixture.record_workspace(&repo, "cancelled", None).await;
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let settings = repositories
        .workspace_settings(daemon, &workspace)
        .await
        .unwrap();
    let seed = SeedKey::new(&repo.id, CARGO_TARGET_CACHE);
    repositories
        .seeds
        .record_progress(&seed, Some(Progress::Behind));

    let applying = repositories.apply_seed(
        daemon,
        &repo,
        &workspace,
        &settings,
        SeedStart::AfterPendingBuild,
    );
    tokio::pin!(applying);
    let waiting = async {
        while repositories
            .prepares_for_seed_build(&workspace.id)
            .is_empty()
        {
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        () = &mut applying => panic!("creation missed the pending warming"),
        () = guard("the newer warming", waiting) => {}
    }
    fixture
        .recorded
        .cancelled_creations
        .lock()
        .unwrap()
        .insert(workspace.id.clone());
    repositories.recheck_seed_waits();
    guard("snapshot selection after cancellation", applying).await;
    assert_eq!(
        fs::read_to_string(workspace.path.join("target/commit")).unwrap(),
        old
    );
}
