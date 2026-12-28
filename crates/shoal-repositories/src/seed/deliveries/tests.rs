use std::{fs, path::PathBuf};

use shoal_core::{
    config::repo::Patience,
    test_support::{commit, git, install_test_script, native_cloning, repository},
};

use super::*;
use crate::{
    seed::{builds::SeedPlan, image::Fetch, starts::tests::freeze_at},
    stand_in::Fixture,
};

/// `out` holds what `input` said when it warmed, and `site` what `out` did.
const CONFIG: &str = "commands.test = { cmd = ['true'], caches = ['out'] }\n\
     [caches.out]\naccess = 'copy'\nwarm = ['./out.sh']\npaths = ['out']\n\
     [caches.site]\naccess = 'copy'\npaths = ['site']\n\
     warm = { cmd = ['./site.sh'], caches = ['out'] }\n";

async fn warmed(fixture: &Fixture) -> (PathBuf, Repository) {
    let checkout = repository(fixture.root.path(), "repo");
    let out = "#!/bin/sh\nmkdir -p out\ncp input out/built\n";
    install_test_script(checkout.join("out.sh"), out);
    // Keeps what earlier warmings left, as a build tool would.
    let site = "#!/bin/sh\nmkdir -p site\ncat out/built >> site/built\n";
    install_test_script(checkout.join("site.sh"), site);
    fs::write(checkout.join("input"), "one\n").unwrap();
    fs::write(checkout.join(".shoal.toml"), CONFIG).unwrap();
    for file in ["out.sh", "site.sh", "input", ".shoal.toml"] {
        commit(&checkout, file);
    }
    let repo = fixture.register(checkout.display()).await;
    (checkout, repo)
}

fn needed(name: &str) -> NeededCache {
    NeededCache {
        name: name.into(),
        patience: Patience::Always,
    }
}

async fn take(fixture: &Fixture, workspace: &Workspace) {
    let caches = [needed("out")];
    let taking = (fixture.repositories).take_warmed(&*fixture.daemon, workspace, &caches);
    taking.await.unwrap();
}

async fn demanded(fixture: &Fixture, workspace: &Workspace) -> Vec<String> {
    let space = Space::from(workspace.clone());
    let caches = [needed("out")];
    let demands = (fixture.repositories).command_demands(&*fixture.daemon, &space, &caches);
    let (demands, _) = demands.await.unwrap();
    demands.into_iter().map(|demand| demand.cache).collect()
}

#[tokio::test]
async fn a_command_takes_the_warmed_outputs_its_worktree_lacks() {
    let fixture = Fixture::new().await;
    let (_, repo) = warmed(&fixture).await;
    if !native_cloning(fixture.root.path()) {
        return;
    }
    let workspace = fixture.record_workspace(&repo, "work", None).await;
    assert_eq!(demanded(&fixture, &workspace).await, ["out"]);
    fixture.repositories.refresh_seeds(&*fixture.daemon).await;

    take(&fixture, &workspace).await;

    let built = workspace.path.join("out/built");
    assert_eq!(fs::read_to_string(&built).unwrap(), "one\n");
    assert!(demanded(&fixture, &workspace).await.is_empty());
}

#[tokio::test]
async fn a_command_keeps_the_outputs_its_worktree_has() {
    let fixture = Fixture::new().await;
    let (_, repo) = warmed(&fixture).await;
    if !native_cloning(fixture.root.path()) {
        return;
    }
    fixture.repositories.refresh_seeds(&*fixture.daemon).await;
    let workspace = fixture.record_workspace(&repo, "work", None).await;
    fs::create_dir(workspace.path.join("out")).unwrap();
    fs::write(workspace.path.join("out/own"), "mine\n").unwrap();

    take(&fixture, &workspace).await;

    let own = fs::read_to_string(workspace.path.join("out/own")).unwrap();
    assert_eq!(own, "mine\n");
    assert!(!workspace.path.join("out/built").exists());
}

#[tokio::test]
async fn a_command_starts_cold_while_nothing_warmed() {
    let fixture = Fixture::new().await;
    let (_, repo) = warmed(&fixture).await;
    let workspace = fixture.record_workspace(&repo, "work", None).await;

    take(&fixture, &workspace).await;

    assert!(!workspace.path.join("out").exists());
}

#[tokio::test]
async fn a_file_the_worktree_changed_is_newer_than_the_outputs_it_takes() {
    let fixture = Fixture::new().await;
    let (_, repo) = warmed(&fixture).await;
    if !native_cloning(fixture.root.path()) {
        return;
    }
    let workspace = fixture.record_workspace(&repo, "work", None).await;
    fs::write(workspace.path.join("input"), "changed\n").unwrap();
    fixture.repositories.refresh_seeds(&*fixture.daemon).await;

    take(&fixture, &workspace).await;

    let modified = |path: &str| {
        let metadata = workspace.path.join(path).metadata();
        metadata.unwrap().modified().unwrap()
    };
    assert!(modified("input") > modified("out/built"));
    assert!(modified("site.sh") <= modified("out/built"));
}

#[tokio::test]
async fn a_file_saved_while_its_outputs_are_cloned_is_newer_than_them() {
    let fixture = Fixture::new().await;
    let (_, repo) = warmed(&fixture).await;
    if !native_cloning(fixture.root.path()) {
        return;
    }
    let workspace = fixture.record_workspace(&repo, "work", None).await;
    fixture.repositories.refresh_seeds(&*fixture.daemon).await;
    // The workspace is reserved once the outputs are staged.
    let staged = Layout::of(&repo, "out").root().join("reset/new/out/built");
    let input = workspace.path.join("input");
    let saved = input.clone();
    *fixture.recorded.on_reserve.lock().unwrap() = Some(Box::new(move || {
        assert!(staged.exists());
        fs::write(saved, "changed\n").unwrap();
    }));

    take(&fixture, &workspace).await;

    let modified = |path: &Path| path.metadata().unwrap().modified().unwrap();
    assert!(modified(&input) > modified(&workspace.path.join("out/built")));
    let state = &fixture.repositories.store.state();
    let state = shoal_store::spaces::workspace_state(state, &workspace.id);
    assert_eq!(state, Some(WorkspaceState::Ready));
}

#[tokio::test]
async fn a_file_stays_newer_than_the_other_outputs_it_made_stale() {
    let fixture = Fixture::new().await;
    let (checkout, repo) = warmed(&fixture).await;
    if !native_cloning(fixture.root.path()) {
        return;
    }
    fs::write(checkout.join(".git/info/exclude"), "object\n").unwrap();
    fixture.repositories.refresh_seeds(&*fixture.daemon).await;
    let workspace = fixture.record_workspace(&repo, "work", None).await;
    // Built from `input` before a checkout last changed it.
    let object = workspace.path.join("object");
    fs::write(&object, "stale\n").unwrap();
    let input = fs::File::open(workspace.path.join("input")).unwrap();
    let now = std::time::SystemTime::now();
    input.set_modified(now).unwrap();
    let earlier = now - std::time::Duration::from_millis(1);
    fs::File::open(&object)
        .unwrap()
        .set_modified(earlier)
        .unwrap();

    take(&fixture, &workspace).await;

    assert!(workspace.path.join("out/built").exists());
    let modified = |path: &str| {
        let metadata = workspace.path.join(path).metadata();
        metadata.unwrap().modified().unwrap()
    };
    assert!(modified("input") > modified("object"));
}

/// The snapshot a worktree at the older commit takes is the kept one, whose
/// lockfile it shares.
#[tokio::test]
async fn a_command_takes_the_snapshot_that_has_its_build_inputs() {
    use shoal_core::config::presets::CARGO_TARGET_CACHE;

    let fixture = Fixture::new().await;
    if !native_cloning(fixture.root.path()) {
        return;
    }
    let checkout = repository(fixture.root.path(), "repo");
    fs::write(checkout.join(".gitignore"), "target/\n").unwrap();
    fs::write(checkout.join(".shoal.toml"), "setup.presets = ['cargo']\n").unwrap();
    commit(&checkout, ".gitignore");
    commit(&checkout, ".shoal.toml");
    let repo = fixture.register(checkout.display()).await;
    let layout = Layout::of(&repo, CARGO_TARGET_CACHE);
    layout.claim().unwrap();
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let mut tips = Vec::new();
    for lock in ["one", "two"] {
        fs::write(checkout.join("Cargo.lock"), lock).unwrap();
        commit(&checkout, "Cargo.lock");
        let tip = git(&checkout, &["rev-parse", "HEAD"]).trim().to_owned();
        let plan = (repositories.seed_plan(daemon, &repo, &layout, Fetch::Local)).await;
        let SeedPlan::Build(plan) = plan.unwrap() else {
            panic!("the preset warms its cache on the host");
        };
        freeze_at(&layout, &plan, &tip).await;
        tips.push(tip);
    }
    let workspace = fixture.record_workspace(&repo, "work", None).await;
    git(&workspace.path, &["reset", "-q", "--hard", &tips[0]]);

    let caches = [needed(CARGO_TARGET_CACHE)];
    let taking = repositories.take_warmed(daemon, &workspace, &caches);
    taking.await.unwrap();

    let taken = fs::read_to_string(workspace.path.join("target/commit"));
    assert_eq!(taken.unwrap(), tips[0]);
}

async fn refresh(fixture: &Fixture, repo: &Repository, cache: &str) {
    let refreshing = (fixture.repositories).refresh_one(&*fixture.daemon, repo, cache);
    refreshing.await;
}

/// What `site` last published, none before it did.
fn site(repo: &Repository) -> Option<String> {
    let snapshot = Snapshot::open(&Layout::of(repo, "site")).unwrap()?;
    Some(fs::read_to_string(snapshot.dir.join("outputs/site/built")).unwrap())
}

async fn shared_inputs(fixture: &Fixture) -> (PathBuf, Repository) {
    let (checkout, repo) = warmed(fixture).await;
    fs::write(checkout.join(".shoal.toml"),
        "[caches.out]\nwarm = ['true']\n[caches.site]\nwarm = { cmd = ['true'], caches = ['out'] }\n").unwrap();
    commit(&checkout, ".shoal.toml");
    (checkout, repo)
}

#[tokio::test]
async fn a_busy_snapshot_releases_admission_before_retrying_the_warming() {
    use crate::seed::state::{Progress, SeedKey};
    use shoal_core::test_support::stalls::guard;
    use std::sync::Arc;

    let fixture = Fixture::new().await;
    let (_, repo) = shared_inputs(&fixture).await;
    let builds = &fixture.recorded.seed_builds;
    let seeds = fixture.repositories.seeds();
    let key = SeedKey::new(&repo.id, "site");
    builds.hold(&repo.id);
    let block_recheck = async {
        builds.asked_for(1).await;
        assert!(seeds.pending(&key));
        let slot = seeds.slot(&SeedKey::new(&repo.id, "out"));
        let _writer = slot.write_snapshot().await;
        let holders = Arc::strong_count(&slot);
        builds.release(&repo.id);
        guard(
            "returning memory before the snapshot wait",
            builds.released.notified(),
        )
        .await;
        guard("the retry waiting for the required seed's slot", async {
            while Arc::strong_count(&slot) == holders {
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert_eq!(
            *builds.asked.borrow(),
            1,
            "no further admission while the writer holds the snapshot"
        );
        assert!(builds.groups.lock().unwrap().is_empty());
        assert_eq!(seeds.progress(&key), Some(Progress::Behind));
        assert!(seeds.failure(&key).is_none());
    };
    tokio::join!(refresh(&fixture, &repo, "site"), block_recheck);
    assert_eq!(*builds.asked.borrow(), 2);
    assert_eq!(builds.runs.lock().unwrap().len(), 1);
    assert_eq!(seeds.progress(&key), Some(Progress::Current));
}

#[tokio::test]
async fn a_snapshot_published_while_queued_is_used_on_the_first_admission() {
    let fixture = Fixture::new().await;
    let (checkout, repo) = shared_inputs(&fixture).await;
    let builds = &fixture.recorded.seed_builds;
    builds.hold(&repo.id);
    let publish = async {
        builds.asked_for(1).await;
        let layout = Layout::of(&repo, "out");
        let slot = fixture.repositories.seed_slot(&repo, &layout);
        let _writer = slot
            .try_write_snapshot()
            .expect("the queued seed released its inputs");
        layout.claim().unwrap();
        let plan = fixture
            .repositories
            .seed_plan(&*fixture.daemon, &repo, &layout, Fetch::Local)
            .await
            .unwrap();
        let SeedPlan::Build(plan) = plan else {
            panic!("out warms")
        };
        let tip = git(&checkout, &["rev-parse", "HEAD"]);
        freeze_at(&layout, &plan, tip.trim()).await;
        builds.release(&repo.id);
    };
    tokio::join!(refresh(&fixture, &repo, "site"), publish);
    assert_eq!(*builds.asked.borrow(), 1);
    assert_eq!(builds.runs.lock().unwrap().len(), 1);
    let site = Snapshot::open(&Layout::of(&repo, "site")).unwrap().unwrap();
    assert!(site.build().needed.contains_key("out"));
}

#[tokio::test]
async fn a_busy_second_checkout_restarts_with_clean_outputs() {
    use shoal_core::test_support::stalls::guard;
    use std::sync::Arc;

    let fixture = Fixture::new().await;
    let (_, repo) = warmed(&fixture).await;
    if !native_cloning(fixture.root.path()) {
        return;
    }
    refresh(&fixture, &repo, "out").await;
    let builds = &fixture.recorded.seed_builds;
    guard("out released its admission", builds.released.notified()).await;
    let gates = &fixture.repositories.gates;
    let gate = gates.git_gate(&repo.id);
    let holders = Arc::strong_count(&gate);
    let between_checkouts = async {
        guard("the first checkout holding Git", async {
            while Arc::strong_count(&gate) == holders {
                tokio::task::yield_now().await;
            }
        })
        .await;
        let _git = guard("Git after the first checkout", gates.lock_git(&repo.id)).await;
        guard(
            "release before the second checkout",
            builds.released.notified(),
        )
        .await;
        let cloned = Layout::of(&repo, "site").worktree().join("out/built");
        assert_eq!(fs::read_to_string(&cloned).unwrap(), "one\n");
        fs::write(cloned, "partial\n").unwrap();
        assert_eq!(*builds.asked.borrow(), 2);
        assert_eq!(builds.runs.lock().unwrap().len(), 1);
    };
    tokio::join!(biased; refresh(&fixture, &repo, "site"), between_checkouts);
    assert_eq!(*builds.asked.borrow(), 3);
    assert_eq!(builds.runs.lock().unwrap().len(), 2);
    assert_eq!(site(&repo).as_deref(), Some("one\n"));
}

#[tokio::test]
async fn a_warming_that_ran_before_one_it_needs_runs_again_after_it() {
    let fixture = Fixture::new().await;
    let (checkout, repo) = warmed(&fixture).await;
    if !native_cloning(fixture.root.path()) {
        return;
    }
    // Without outputs to start from, it fails.
    refresh(&fixture, &repo, "site").await;
    assert_eq!(site(&repo), None);
    refresh(&fixture, &repo, "out").await;
    refresh(&fixture, &repo, "site").await;
    assert_eq!(site(&repo).as_deref(), Some("one\n"));

    fs::write(checkout.join("input"), "two\n").unwrap();
    commit(&checkout, "input");
    refresh(&fixture, &repo, "site").await;
    assert_eq!(site(&repo).as_deref(), Some("one\n"));
    refresh(&fixture, &repo, "out").await;
    refresh(&fixture, &repo, "site").await;
    assert_eq!(site(&repo).as_deref(), Some("two\n"));
}

#[tokio::test]
async fn a_warming_starts_with_the_tracked_files_and_the_outputs_beside_them() {
    let fixture = Fixture::new().await;
    let (checkout, repo) = warmed(&fixture).await;
    if !native_cloning(fixture.root.path()) {
        return;
    }
    fs::create_dir(checkout.join("site")).unwrap();
    fs::write(checkout.join("site/index.html"), "page\n").unwrap();
    commit(&checkout, "site/index.html");
    fs::create_dir(checkout.join("out")).unwrap();
    fs::write(checkout.join("out/notes"), "earlier\n").unwrap();
    commit(&checkout, "out/notes");
    refresh(&fixture, &repo, "out").await;
    fs::write(checkout.join("out/notes"), "tip\n").unwrap();
    commit(&checkout, "out/notes");
    refresh(&fixture, &repo, "site").await;

    assert_eq!(site(&repo).as_deref(), Some("one\n"));
    let notes = fs::read_to_string(Layout::of(&repo, "site").worktree().join("out/notes"));
    assert_eq!(notes.unwrap(), "tip\n");
    let snapshot = Snapshot::open(&Layout::of(&repo, "site")).unwrap().unwrap();
    let page = fs::read_to_string(snapshot.dir.join("outputs/site/index.html"));
    assert_eq!(page.unwrap(), "page\n");
}

#[tokio::test]
async fn a_warming_starts_from_the_newest_outputs_of_the_cache_it_needs() {
    let fixture = Fixture::new().await;
    let (checkout, repo) = warmed(&fixture).await;
    if !native_cloning(fixture.root.path()) {
        return;
    }
    refresh(&fixture, &repo, "out").await;
    refresh(&fixture, &repo, "site").await;
    assert_eq!(site(&repo).as_deref(), Some("one\n"));

    fs::write(checkout.join("input"), "two\n").unwrap();
    commit(&checkout, "input");
    refresh(&fixture, &repo, "out").await;
    refresh(&fixture, &repo, "site").await;

    // Neither its own earlier outputs nor the earlier copy of `out` remain.
    assert_eq!(site(&repo).as_deref(), Some("two\n"));
    let demands = fixture.recorded.seed_builds.demands.lock().unwrap().clone();
    let needs: Vec<_> = (demands.iter())
        .filter(|(cache, _)| cache == "site")
        .flat_map(|(_, demands)| demands.iter().map(|demand| demand.cache.clone()))
        .collect();
    assert_eq!(needs, ["out", "out"]);
    assert_eq!(git(&checkout, &["status", "--porcelain"]), "");
}
