use shoal_daemon_base::seed_starts::SeedStart;
use std::{fs, path::Path};

use shoal_core::test_support::{commit, git, native_cloning, repository};
use shoal_protocol::model::Repository;

use crate::{
    seed::{
        Layout, Snapshot, TrackedFiles,
        builds::{Plan, SeedPlan},
        image::Fetch,
        tests::copy,
    },
    stand_in::Fixture,
};

/// Freeze a snapshot of `commit` under `plan` whose `target/commit` names
/// it, keeping the snapshots older than it.
async fn freeze_at(layout: &Layout, plan: &Plan, commit: &str) {
    let marker = layout.worktree().join("target/commit");
    fs::create_dir_all(marker.parent().unwrap()).unwrap();
    fs::write(&marker, commit).unwrap();
    let paths = ["target".to_owned()];
    let keep: Vec<_> = (layout.snapshots().unwrap().into_iter())
        .map(|snapshot| snapshot.dir)
        .collect();
    let staged = Snapshot::stage_with(&copy, &crate::seed::Btrfs, layout, &paths)
        .await
        .unwrap();
    let built = (commit.into(), plan.settings.clone(), Default::default());
    staged
        .install(layout, built, TrackedFiles::default(), &keep)
        .unwrap();
    layout.remove_retired().unwrap();
}

/// Commit `Cargo.lock` holding `content` and return the commit.
fn lock(checkout: &Path, content: &str) -> String {
    fs::write(checkout.join("Cargo.lock"), content).unwrap();
    commit(checkout, "Cargo.lock");
    git(checkout, &["rev-parse", "HEAD"]).trim().to_owned()
}

/// The commit whose snapshot the new workspace `name`, at `at`, starts
/// from.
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
    let layout = Layout::of(&repo);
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
