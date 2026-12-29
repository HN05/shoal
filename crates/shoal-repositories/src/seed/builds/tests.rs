use shoal_core::test_support::stalls::{HANG_LIMIT, guard, guard_within};
use shoal_daemon_base::{events::shoal_log, seed_starts::SeedStart};
use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use rustix::process::{Pid, test_kill_process};
use shoal_core::{
    config::presets::CARGO_TARGET_CACHE,
    presets::Preset,
    test_support::{commit, git, install_test_script, native_cloning, repository},
};
use shoal_protocol::{
    alerts::AlertKind,
    log::{LogEntry, LogFilter},
    model::{Repository, Workspace},
};

use super::run;
use crate::{
    daemon::{Daemon, SeedJobs},
    seed::{
        Layout, SeedDir, Snapshot,
        state::{Progress, SeedKey},
    },
    stand_in::{self, Fixture},
};

/// A seed that warms the copy cache `out` by running `seed.sh`.
const SEED: &str = "setup.caches = ['out']\n[caches.out]\naccess = 'copy'\nwarm = ['./seed.sh']\npaths = ['out']\n";

async fn start(fixture: &Fixture, repo: &Repository, name: &str) -> Workspace {
    let workspace = fixture.record_workspace(repo, name, None).await;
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
    workspace
}

async fn refresh(fixture: &Fixture) {
    fixture.repositories.refresh_seeds(&*fixture.daemon).await;
}

async fn seed_failures(fixture: &Fixture) -> Vec<String> {
    let notifications = fixture.repositories.notifications.list(true, 10).await;
    (notifications.unwrap().into_iter())
        .filter(|notification| notification.kind == AlertKind::SeedFailed)
        .map(|notification| notification.message)
        .collect()
}

/// Without native cloning a seed build fails at its clone and is reported,
/// never copied.
async fn assert_clone_refused(fixture: &Fixture, layout: &Layout) {
    assert!(Snapshot::open(layout).unwrap().is_none());
    let failures = seed_failures(fixture).await;
    assert!(!failures.is_empty(), "{failures:?}");
}

async fn seeded(fixture: &Fixture, script: &str) -> (PathBuf, Repository) {
    seeded_as(fixture, "repo", script).await
}

async fn seeded_as(fixture: &Fixture, name: &str, script: &str) -> (PathBuf, Repository) {
    let checkout = repository(fixture.root.path(), name);
    install_test_script(checkout.join("seed.sh"), script);
    fs::write(checkout.join(".shoal.toml"), SEED).unwrap();
    for file in ["seed.sh", ".shoal.toml"] {
        commit(&checkout, file);
    }
    let repo = fixture.register(checkout.display()).await;
    (checkout, repo)
}

#[tokio::test]
async fn a_seed_blocked_before_checkout_releases_admission_until_git_is_free() {
    let fixture = Fixture::new().await;
    let (_, repo) = seeded(&fixture, "#!/bin/sh\nexit 0\n").await;
    let git = fixture.repositories.gates.lock_git(&repo.id).await;
    let gate = fixture.repositories.gates.git_gate(&repo.id);
    let holders = Arc::strong_count(&gate);
    let builds = &fixture.recorded.seed_builds;
    let waiting = async {
        guard("the seed waiting for Git", async {
            while Arc::strong_count(&gate) == holders {
                tokio::task::yield_now().await;
            }
        })
        .await;
        use futures_util::FutureExt as _;

        assert_eq!(*builds.asked.borrow(), 1);
        assert!(builds.released.notified().now_or_never().is_some());
        let key = SeedKey::new(&repo.id, "out");
        let seeds = fixture.repositories.seeds();
        assert_eq!(seeds.progress(&key), Some(Progress::Behind));
        assert!(!seeds.stopped_last(&key));
        assert!(seeds.failure(&key).is_none());
        assert!(seed_failures(&fixture).await.is_empty());
        drop(git);
    };
    tokio::join!(refresh(&fixture), waiting);
    assert_eq!(*builds.asked.borrow(), 2);
    assert_eq!(builds.runs.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_seed_releases_admission_before_waiting_to_publish_its_snapshot() {
    let fixture = Fixture::new().await;
    let (checkout, repo) = seeded(&fixture, "#!/bin/sh\nexit 0\n").await;
    fs::write(
        checkout.join(".shoal.toml"),
        "[caches.out]\nwarm = ['./seed.sh']\n",
    )
    .unwrap();
    let seeds = fixture.repositories.seeds();
    let key = SeedKey::new(&repo.id, "out");
    let slot = seeds.slot(&key);
    let reader = slot.read_snapshot().await;
    let builds = &fixture.recorded.seed_builds;
    let reading = async {
        use futures_util::FutureExt as _;

        guard("the writer waiting to publish", async {
            while slot.try_read_snapshot().is_some() {
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert!(
            builds.released.notified().now_or_never().is_some(),
            "publication kept the reservation"
        );
        assert!(matches!(
            builds.groups.lock().unwrap().as_slice(),
            [Some(_), None]
        ));
        assert!(matches!(
            seeds.progress(&key),
            Some(Progress::Building { .. })
        ));
        drop(reader);
    };
    tokio::join!(refresh(&fixture), reading);
    assert_eq!(seeds.progress(&key), Some(Progress::Current));
}

#[tokio::test]
async fn a_failed_recheck_retries_the_same_commit_on_the_next_refresh() {
    let fixture = Fixture::new().await;
    let (checkout, repo) = seeded(&fixture, "#!/bin/sh\nexit 0\n").await;
    let tip = git(&checkout, &["rev-parse", "main"]);
    let builds = &fixture.recorded.seed_builds;
    builds.hold(&repo.id);
    let lose_tip = async {
        builds.asked_for(1).await;
        git(&checkout, &["update-ref", "-d", "refs/heads/main"]);
        builds.release(&repo.id);
    };
    tokio::join!(refresh(&fixture), lose_tip);
    assert!(builds.runs.lock().unwrap().is_empty());
    assert_eq!(seed_failures(&fixture).await.len(), 1);
    let key = SeedKey::new(&repo.id, "out");
    assert!(fixture.repositories.seeds().failure(&key).is_none());

    git(&checkout, &["update-ref", "refs/heads/main", tip.trim()]);
    refresh(&fixture).await;
    assert_eq!(builds.runs.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_failed_build_is_reported_once_per_commit() {
    let fixture = Fixture::new().await;
    let (checkout, repo) = seeded(&fixture, "#!/bin/sh\necho broken\nexit 3\n").await;
    let layout = Layout::of(&repo, "out");
    // A strained host still builds: the agent queue's admission alone
    // decides when.
    fixture.recorded.strain(true);
    refresh(&fixture).await;
    let log = fs::read_to_string(layout.log()).unwrap();
    assert!(log.contains("broken\n"), "{log}");
    fs::remove_file(layout.log()).unwrap();
    refresh(&fixture).await;
    assert!(!layout.log().exists(), "the failed commit is not rebuilt");
    let progress = fixture
        .repositories
        .seeds()
        .progress(&SeedKey::new(&repo.id, "out"));
    assert_eq!(progress, Some(Progress::Failed));
    // Other settings at the same commit are a new build.
    fs::write(
        checkout.join(".shoal.toml"),
        format!("{SEED}[env]\nMODE = 'seed'\n"),
    )
    .unwrap();
    refresh(&fixture).await;
    assert!(layout.log().exists(), "changed settings rebuild");
    // Returning to the failed settings retries them.
    fs::remove_file(layout.log()).unwrap();
    fs::write(checkout.join(".shoal.toml"), SEED).unwrap();
    refresh(&fixture).await;
    assert!(layout.log().exists(), "a revisited failure is retried");
    assert!(!seed_failures(&fixture).await.is_empty());
    assert!(Snapshot::open(&layout).unwrap().is_none());
}

fn move_branch(checkout: &std::path::Path) {
    fs::write(checkout.join("other"), "moved\n").unwrap();
    commit(checkout, "other");
}

/// The messages of the seed failures in this machine's log, oldest first.
async fn seed_news(fixture: &Fixture) -> Vec<String> {
    let shown = shoal_log::read(&fixture.repositories.store, LogFilter::All, 50).await;
    (shown.unwrap().entries.into_iter())
        .filter_map(|entry| match entry {
            LogEntry::Shoal(event) => event.details.news,
            _ => None,
        })
        .filter(|news| news.kind == AlertKind::SeedFailed)
        .map(|news| news.message)
        .collect()
}

#[tokio::test]
async fn a_seed_that_stays_broken_is_machine_news_once_until_it_builds() {
    let fixture = Fixture::new().await;
    let broken = "#!/bin/sh\nexit 3\n";
    let (checkout, repo) = seeded(&fixture, broken).await;
    let layout = Layout::of(&repo, "out");
    refresh(&fixture).await;
    if !native_cloning(layout.root()) {
        return assert_clone_refused(&fixture, &layout).await;
    }
    move_branch(&checkout);
    refresh(&fixture).await;
    assert_eq!(seed_news(&fixture).await.len(), 1);
    for (script, told) in [("#!/bin/sh\nmkdir -p out\n", 1), (broken, 2)] {
        install_test_script(checkout.join("seed.sh"), script);
        commit(&checkout, "seed.sh");
        refresh(&fixture).await;
        assert_eq!(seed_news(&fixture).await.len(), told, "{script}");
    }
    let news = seed_news(&fixture).await;
    assert!(news[0].contains("Warming out for repo failed"), "{news:?}");
}

#[tokio::test]
async fn a_build_that_waited_builds_the_tip_at_its_admission() {
    let fixture = Fixture::new().await;
    let script = "#!/bin/sh\nmkdir -p out\ngit rev-parse HEAD > out/commit\n";
    let (checkout, repo) = seeded(&fixture, script).await;
    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&repo.id);
    let moving = async {
        builds.asked_for(1).await;
        let git = fixture
            .repositories
            .gates
            .try_lock_git(&repo.id)
            .expect("the queued seed must release Git");
        for change in ["first", "second", "third"] {
            fs::write(checkout.join("other"), change).unwrap();
            commit(&checkout, "other");
        }
        drop(git);
        builds.release(&repo.id);
    };
    tokio::join!(refresh(&fixture), moving);
    assert_eq!(*builds.asked.borrow(), 1, "branch moves cost no turns");
    let built = fs::read_to_string(Layout::of(&repo, "out").worktree().join("out/commit"));
    let tip = git(&checkout, &["rev-parse", "main"]);
    assert_eq!(built.unwrap().trim(), tip.trim());
    assert_eq!(builds.runs.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_changed_exclusive_cache_requires_a_new_admission() {
    let fixture = Fixture::new().await;
    let (checkout, repo) = seeded(&fixture, "#!/bin/sh\nexit 0\n").await;
    let builds = &fixture.recorded.seed_builds;
    builds.hold(&repo.id);
    let change = async {
        builds.asked_for(1).await;
        fs::write(
            checkout.join(".shoal.toml"),
            "[caches.out]\naccess = 'wait'\nwarm = ['./seed.sh']\n",
        )
        .unwrap();
        commit(&checkout, ".shoal.toml");
        builds.release(&repo.id);
    };
    tokio::join!(refresh(&fixture), change);
    assert_eq!(builds.runs.lock().unwrap().len(), 1);
    let requests = builds.exclusive.lock().unwrap();
    assert_eq!(*requests, [vec![], vec!["out".to_owned()]]);
}

#[tokio::test]
async fn a_seed_is_behind_while_its_build_waits_and_current_once_built() {
    let fixture = Fixture::new().await;
    let script = "#!/bin/sh\nmkdir -p out\necho built > out/built\n";
    let (_, repo) = seeded(&fixture, script).await;
    let layout = Layout::of(&repo, "out");
    if !native_cloning(fixture.root.path()) {
        refresh(&fixture).await;
        return assert_clone_refused(&fixture, &layout).await;
    }
    let seeds = fixture.repositories.seeds();
    assert_eq!(
        seeds.progress(&SeedKey::new(&repo.id, "out")),
        None,
        "no refresh looked yet"
    );
    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&repo.id);
    let waiting = async {
        builds.asked_for(1).await;
        assert_eq!(
            seeds.progress(&SeedKey::new(&repo.id, "out")),
            Some(Progress::Behind)
        );
        builds.release(&repo.id);
    };
    tokio::join!(refresh(&fixture), waiting);
    assert_eq!(
        seeds.progress(&SeedKey::new(&repo.id, "out")),
        Some(Progress::Current)
    );
}

#[tokio::test]
async fn an_admitted_build_gives_up_for_a_tip_the_snapshot_holds() {
    let fixture = Fixture::new().await;
    let script = "#!/bin/sh\nmkdir -p out\necho built > out/built\n";
    let (checkout, repo) = seeded(&fixture, script).await;
    let layout = Layout::of(&repo, "out");
    refresh(&fixture).await;
    if !native_cloning(layout.root()) {
        return assert_clone_refused(&fixture, &layout).await;
    }
    let built = git(&checkout, &["rev-parse", "main"]);
    move_branch(&checkout);
    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&repo.id);
    let returning = async {
        builds.asked_for(2).await;
        git(&checkout, &["reset", "-q", "--hard", built.trim()]);
        builds.release(&repo.id);
    };
    tokio::join!(refresh(&fixture), returning);
    assert_eq!(builds.runs.lock().unwrap().len(), 1, "no second build ran");
}

#[tokio::test]
async fn a_build_waiting_for_its_admission_delays_no_other_repository_s() {
    let fixture = Fixture::new().await;
    let script = "#!/bin/sh\nmkdir -p out\n";
    let (_, waiting) = seeded_as(&fixture, "waiting", script).await;
    let (_, other) = seeded_as(&fixture, "other", script).await;
    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&waiting.id);
    let daemon: Arc<dyn Daemon> = fixture.daemon.clone();
    let running = tokio::spawn(run(fixture.repositories.clone(), daemon));
    let other_built = async {
        while builds.runs.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    guard(
        "the other repository's build while the first waits",
        other_built,
    )
    .await;
    running.abort();
    assert!(Layout::of(&other, "out").log().exists());
    assert!(
        !Layout::of(&waiting, "out").log().exists(),
        "the held build waits"
    );
}

#[tokio::test]
async fn a_preset_builds_and_keeps_its_tool_outputs() {
    let fixture = Fixture::new().await;
    let checkout = repository(fixture.root.path(), "repo");
    fs::write(
        checkout.join("Cargo.toml"),
        "[package]\nname = \"seeded\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::create_dir(checkout.join("src")).unwrap();
    fs::write(checkout.join("src/lib.rs"), "").unwrap();
    // The runner's own target directory must not take the build.
    fs::write(
        checkout.join(".shoal.toml"),
        "setup.presets = ['cargo']\n[env]\nCARGO_TARGET_DIR = '{worktree_path}/target'\n",
    )
    .unwrap();
    for file in ["Cargo.toml", "src/lib.rs", ".shoal.toml"] {
        commit(&checkout, file);
    }
    let repo = fixture.register(checkout.display()).await;
    refresh(&fixture).await;
    let layout = Layout::of(&repo, CARGO_TARGET_CACHE);
    let log = fs::read_to_string(layout.log()).unwrap();
    let built = layout.worktree().join("target/debug/libseeded.rlib");
    assert!(built.is_file(), "{log}");
    // The first build deletes all that an earlier one could have left.
    assert!(log.starts_with("$ rustc -vV\n"), "{log}");
    assert!(log.contains("$ cargo clean\n"), "{log}");
    if !native_cloning(layout.root()) {
        return assert_clone_refused(&fixture, &layout).await;
    }
    let snapshot = Snapshot::open(&layout).unwrap().unwrap();
    assert!(snapshot.toolchains[&Preset::Cargo].starts_with("rustc "));
    let workspace = start(&fixture, &repo, "feature").await;
    assert!(workspace.path.join("target/debug").is_dir());

    // A change to the code alone builds on the outputs.
    fs::write(checkout.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    commit(&checkout, "src/lib.rs");
    refresh(&fixture).await;
    let log = fs::read_to_string(layout.log()).unwrap();
    assert!(!log.contains("cargo clean"), "{log}");
    assert!(log.contains("$ cargo clippy --all-targets\n"), "{log}");
}

/// A repository whose seed runs `presets` with the fake tools of its `bin`:
/// `cargo` records each command in `target` and fails at `clippy` as a
/// toolchain without clippy does, and `npm ci` exits with `npm_exit`.
async fn fake_tools(fixture: &Fixture, presets: &str, npm_exit: i32) -> (PathBuf, Repository) {
    let checkout = repository(fixture.root.path(), "repo");
    let tools = [
        ("bin/rustc", "#!/bin/sh\necho 'rustc 1.100.0'\n".to_owned()),
        (
            "bin/cargo",
            "#!/bin/sh\ncase \"$1\" in\nclean) ;;\n\
             clippy) echo 'error: no such command: `clippy`' >&2; exit 101 ;;\n\
             *) mkdir -p target && touch \"target/$1\" ;;\nesac\n"
                .to_owned(),
        ),
        ("bin/npm", format!("#!/bin/sh\nexit {npm_exit}\n")),
    ];
    for (path, script) in &tools {
        install_test_script(checkout.join(path), script);
        commit(&checkout, path);
    }
    fs::write(
        checkout.join(".shoal.toml"),
        format!("setup.presets = {presets}\n[env]\nPATH = '{{worktree_path}}/bin:/usr/bin:/bin'\n"),
    )
    .unwrap();
    commit(&checkout, ".shoal.toml");
    let repo = fixture.register(checkout.display()).await;
    (checkout, repo)
}

#[tokio::test]
async fn a_failed_soft_step_keeps_the_other_steps_outputs() {
    let fixture = Fixture::new().await;
    let (checkout, repo) = fake_tools(&fixture, "['cargo']", 0).await;
    refresh(&fixture).await;
    let layout = Layout::of(&repo, CARGO_TARGET_CACHE);
    if !native_cloning(layout.root()) {
        return assert_clone_refused(&fixture, &layout).await;
    }
    let snapshot = Snapshot::open(&layout).unwrap().unwrap();
    assert_eq!(
        snapshot.commit,
        git(&checkout, &["rev-parse", "main"]).trim()
    );
    let failures = seed_failures(&fixture).await;
    assert!(
        (failures.iter())
            .any(|message| message.contains("cargo clippy --all-targets exited with 101")),
        "{failures:?}"
    );
    let workspace = start(&fixture, &repo, "feature").await;
    for built in ["build", "test", "check"] {
        assert!(
            workspace.path.join("target").join(built).is_file(),
            "{built}"
        );
    }
    // The snapshot is current, so the same tip and settings do not rebuild.
    fs::remove_file(layout.log()).unwrap();
    refresh(&fixture).await;
    assert!(!layout.log().exists(), "the seed is not rebuilt");
}

#[tokio::test]
async fn a_failing_preset_leaves_the_other_preset_s_cache_usable() {
    let fixture = Fixture::new().await;
    let (_, repo) = fake_tools(&fixture, "['cargo', 'npm']", 1).await;
    refresh(&fixture).await;
    let npm = Layout::of(&repo, "preset.npm");
    let log = fs::read_to_string(npm.log()).unwrap();
    assert!(log.contains("$ npm ci\n"), "{log}");
    assert!(Snapshot::open(&npm).unwrap().is_none());
    let failures = seed_failures(&fixture).await;
    let failed = |failure: &str| (failures.iter()).any(|message| message.contains(failure));
    assert!(failed("npm ci exited with 1"), "{failures:?}");
    let cargo = Layout::of(&repo, CARGO_TARGET_CACHE);
    if !native_cloning(cargo.root()) {
        return assert_clone_refused(&fixture, &cargo).await;
    }
    assert!(Snapshot::open(&cargo).unwrap().is_some());
    // The soft step's failure in the other cache is reported on its own.
    assert!(
        failed("cargo clippy --all-targets exited with 101"),
        "{failures:?}"
    );
}

#[tokio::test]
async fn new_workspaces_take_the_spare_which_is_then_refilled() {
    let fixture = Fixture::new().await;
    let script = "#!/bin/sh\nmkdir -p out\necho built > out/built\n";
    let (_, repo) = seeded(&fixture, script).await;
    refresh(&fixture).await;
    let layout = Layout::of(&repo, "out");
    if !native_cloning(layout.root()) {
        return assert_clone_refused(&fixture, &layout).await;
    }
    let repositories = &fixture.repositories;
    // The new snapshot asked for its spare.
    let wanted = repositories.seeds().spare_wanted();
    guard("the build's want of a spare", wanted).await;
    repositories.refill_spares(&*fixture.daemon).await;
    assert!(layout.has_spare());
    let workspace = start(&fixture, &repo, "feature").await;
    assert_eq!(
        fs::read_to_string(workspace.path.join("out/built")).unwrap(),
        "built\n"
    );
    assert!(!layout.has_spare());
    let wanted = repositories.seeds().spare_wanted();
    guard("the want of another spare", wanted).await;
    repositories.refill_spares(&*fixture.daemon).await;
    assert!(layout.has_spare());
}

#[tokio::test]
async fn a_job_in_its_workspace_s_containers_starts_without_a_seed_built_on_the_host() {
    let fixture = Fixture::new().await;
    let script = "#!/bin/sh\nmkdir -p out\necho built > out/built\n";
    let (_, repo) = seeded(&fixture, script).await;
    refresh(&fixture).await;
    let layout = Layout::of(&repo, "out");
    if !native_cloning(layout.root()) {
        return assert_clone_refused(&fixture, &layout).await;
    }
    let workspace = fixture.record_workspace(&repo, "ci", None).await;
    fixture.recorded.run_job_in_containers(&workspace.id);
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    (repositories.apply_seed(
        daemon,
        &repo,
        &workspace,
        &settings.unwrap(),
        SeedStart::AfterPendingBuild,
    ))
    .await;
    assert!(!workspace.path.join("out").exists());
    let on_host = start(&fixture, &repo, "feature").await;
    assert!(on_host.path.join("out/built").exists());
}

#[tokio::test]
async fn repository_removal_cancels_a_running_build() {
    let fixture = Fixture::supplying(stand_in::unused).await;
    let script = "#!/bin/sh\ntouch started\nexec sleep 600\n";
    let (_, repo) = seeded(&fixture, script).await;
    let layout = Layout::of(&repo, "out");
    let refresh = refresh(&fixture);
    let removal = async {
        // The command starts only while its build holds the slot.
        let started = layout.worktree().join("started");
        let wait = async {
            while !started.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        guard("the build's start", wait).await;
        let repositories = &fixture.repositories;
        repositories
            .remove(&*fixture.daemon, &repo.id, crate::ForeignWorktrees::Refuse)
            .await
            .unwrap();
        assert!(!layout.root().exists());
    };
    guard("the cancelled build's return", async {
        tokio::join!(refresh, removal)
    })
    .await;
}

#[tokio::test]
async fn the_first_refresh_removes_an_earlier_daemon_s_container_before_any_build() {
    let runtime = stand_in::containers::Removing::default();
    let supplied = runtime.clone();
    let fixture = Fixture::supplying(move |daemon| daemon.containers = Box::new(supplied)).await;
    // No seed to plan, so nothing but the recovery reaches the runtime.
    let checkout = repository(fixture.root.path(), "repo");
    let repo = fixture.register(checkout.display()).await;
    let layout = Layout::of(&repo, "out");
    layout.claim().unwrap();
    fs::write(layout.container_marker(), "unix:///run/podman.sock").unwrap();
    refresh(&fixture).await;
    refresh(&fixture).await;
    let removed = runtime.removed.lock().unwrap().clone();
    assert_eq!(removed, [format!("shoal-seed-{}-out", repo.id)]);
}

#[tokio::test]
async fn a_seed_image_pull_leaves_the_build_slot_free() {
    let runtime = stand_in::containers::Removing {
        blocked_pull: Some(Arc::default()),
        ..Default::default()
    };
    let pull = runtime.blocked_pull.clone().unwrap();
    let fixture = Fixture::supplying(move |daemon| daemon.containers = Box::new(runtime)).await;
    let (checkout, repo) = seeded(&fixture, "#!/bin/sh\nexit 0\n").await;
    fixture.recorded.run_job_in_containers(&"ci".into());
    fs::write(
        checkout.join(".shoal.toml"),
        format!("setup.image = 'rust:1'\n{SEED}"),
    )
    .unwrap();
    commit(&checkout, ".shoal.toml");
    let refreshing = refresh(&fixture);
    tokio::pin!(refreshing);
    tokio::select! {
        () = &mut refreshing => panic!("the image pull is blocked"),
        () = guard("the image pull", pull.notified()) => {}
    }
    let key = SeedKey::new(&repo.id, "out");
    let slot = fixture.repositories.seeds().slot(&key);
    let _build = guard("the free build slot", slot.lock_build()).await;
}

#[tokio::test]
async fn a_build_in_an_image_asks_for_its_whole_memory_and_one_on_the_host_for_grants() {
    let runtime = stand_in::containers::Removing::default();
    let supplied = runtime.clone();
    let fixture = Fixture::supplying(move |daemon| daemon.containers = Box::new(supplied)).await;
    let (checkout, repo) = seeded(&fixture, "#!/bin/sh\nmkdir -p out\n").await;
    let builds = fixture.recorded.seed_builds.clone();
    refresh(&fixture).await;
    // The runner takes the repository's `[shoal, docker]` jobs from now on.
    fixture.recorded.run_job_in_containers(&"ci".into());
    fs::write(
        checkout.join(".shoal.toml"),
        "setup.image = 'rust:1'\nsetup.caches = ['out']\n[caches.out]\naccess = 'copy'\nwarm = ['./seed.sh']\npaths = ['out']\n",
    )
    .unwrap();
    commit(&checkout, ".shoal.toml");
    builds.hold(&repo.id);
    let asked = async {
        builds.asked_for(2).await;
        builds.release(&repo.id);
    };
    tokio::join!(refresh(&fixture), asked);
    let jobs = builds.jobs.lock().unwrap().clone();
    assert_eq!(jobs, [SeedJobs::Granted, SeedJobs::Unbounded]);
}

#[tokio::test]
async fn a_runtime_that_does_not_answer_keeps_the_seed_s_snapshot() {
    let supplied = stand_in::containers::Unanswering;
    let fixture = Fixture::supplying(move |daemon| daemon.containers = Box::new(supplied)).await;
    let (checkout, _) = seeded(&fixture, "#!/bin/sh\nmkdir -p out\n").await;
    let builds = fixture.recorded.seed_builds.clone();
    refresh(&fixture).await;
    fixture.recorded.run_job_in_containers(&"ci".into());
    fs::write(
        checkout.join(".shoal.toml"),
        "setup.image = 'rust:1'\nsetup.caches = ['out']\n[caches.out]\naccess = 'copy'\nwarm = ['./seed.sh']\npaths = ['out']\n",
    )
    .unwrap();
    commit(&checkout, ".shoal.toml");
    refresh(&fixture).await;
    // Only the build before the image: a build on the host now would be
    // undone by a full rebuild in the image once the runtime answers.
    let jobs = builds.jobs.lock().unwrap().clone();
    assert_eq!(jobs, [SeedJobs::Granted]);
    assert!(seed_failures(&fixture).await.is_empty());
}

#[tokio::test]
async fn a_removed_seed_is_neither_applied_nor_kept() {
    let fixture = Fixture::new().await;
    let script = "#!/bin/sh\nmkdir -p out\ntouch out/built\n";
    let (checkout, repo) = seeded(&fixture, script).await;
    refresh(&fixture).await;
    let layout = Layout::of(&repo, "out");
    if !native_cloning(layout.root()) {
        return assert_clone_refused(&fixture, &layout).await;
    }
    assert!(Snapshot::open(&layout).unwrap().is_some());
    // Outputs built under other settings are not applied.
    fs::write(
        checkout.join(".shoal.toml"),
        format!("{SEED}[env]\nMODE = 'other'\n"),
    )
    .unwrap();
    commit(&checkout, ".shoal.toml");
    let changed = start(&fixture, &repo, "changed").await;
    assert!(!changed.path.join("out").exists());
    git(&checkout, &["rm", "-q", ".shoal.toml"]);
    git(&checkout, &["commit", "-q", "-m", "Drop the seed"]);
    let workspace = start(&fixture, &repo, "feature").await;
    assert!(!workspace.path.join("out").exists());
    refresh(&fixture).await;
    assert!(!layout.root().exists());
}

#[tokio::test]
async fn removal_keeps_a_seed_worktree_shoal_did_not_create() {
    let fixture = Fixture::supplying(stand_in::unused).await;
    let (_, repo) = seeded(&fixture, "#!/bin/sh\n").await;
    let layout = Layout::of(&repo, "out");
    fs::create_dir_all(layout.worktree()).unwrap();
    fs::write(layout.worktree().join("keep"), "user data").unwrap();
    let repositories = &fixture.repositories;
    assert!(
        repositories
            .remove(&*fixture.daemon, &repo.id, crate::ForeignWorktrees::Refuse)
            .await
            .is_err()
    );
    assert!(layout.worktree().join("keep").exists());
}

#[tokio::test]
async fn processes_a_build_leaves_behind_are_stopped() {
    let fixture = Fixture::new().await;
    let script = "#!/bin/sh\nsleep 600 &\necho $! > ../leftover\nmkdir -p out\n";
    let (_, repo) = seeded(&fixture, script).await;
    refresh(&fixture).await;
    let layout = Layout::of(&repo, "out");
    let pid: i32 = fs::read_to_string(layout.root().join("leftover"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let process = Pid::from_raw(pid).expect("a process ID");
    // A killed orphan stays a zombie where nothing reaps it, as in a
    // container without an init process; that still counts as stopped.
    let running = || {
        let zombie = fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
            stat.rsplit_once(") ")
                .is_some_and(|(_, rest)| rest.starts_with('Z'))
        });
        let exists = test_kill_process(process).is_ok();
        exists && !zombie
    };
    guard("the leftover process's stop", async {
        while running() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

#[tokio::test]
async fn removal_keeps_a_symlinked_seed_worktree() {
    let fixture = Fixture::supplying(stand_in::unused).await;
    let (_, repo) = seeded(&fixture, "#!/bin/sh\nmkdir -p out\n").await;
    refresh(&fixture).await;
    let layout = Layout::of(&repo, "out");
    if !layout.worktree().exists() {
        return; // The seed was not created on this filesystem.
    }
    // The real worktree moves away and a symlink takes its place.
    let moved = fixture.root.path().join("moved");
    fs::rename(layout.worktree(), &moved).unwrap();
    git(&repo.path, &["worktree", "repair", moved.to_str().unwrap()]);
    std::os::unix::fs::symlink(&moved, layout.worktree()).unwrap();
    let repositories = &fixture.repositories;
    assert!(
        repositories
            .remove(&*fixture.daemon, &repo.id, crate::ForeignWorktrees::Refuse)
            .await
            .is_err()
    );
    assert!(moved.join("seed.sh").exists());
}

#[tokio::test]
async fn a_start_clones_while_a_refill_reads_the_snapshot() {
    let fixture = Fixture::new().await;
    let script = "#!/bin/sh\nmkdir -p out\necho built > out/built\n";
    let (_, repo) = seeded(&fixture, script).await;
    refresh(&fixture).await;
    let layout = Layout::of(&repo, "out");
    if !native_cloning(layout.root()) {
        return assert_clone_refused(&fixture, &layout).await;
    }
    // A refill reads the snapshot for its whole clone.
    let slot = fixture
        .repositories
        .seeds()
        .slot(&SeedKey::new(&repo.id, "out"));
    let _refill = slot.read_snapshot().await;
    let started = start(&fixture, &repo, "feature");
    let workspace = guard("the start, which does not wait for the refill", started).await;
    assert_eq!(
        fs::read_to_string(workspace.path.join("out/built")).unwrap(),
        "built\n"
    );
}

#[tokio::test]
async fn a_build_protection_stops_is_no_failure_and_builds_again() {
    let fixture = Fixture::new().await;
    // The first build waits to be stopped; the next one builds.
    let script = "#!/bin/sh\nif [ -e stopped ]; then mkdir -p out; exit 0; fi\n\
                  touch stopped\nwhile :; do sleep 1; done\n";
    let (_checkout, repo) = seeded(&fixture, script).await;
    let layout = Layout::of(&repo, "out");
    let builds = fixture.recorded.seed_builds.clone();
    let stopping = tokio::spawn(async move {
        while !layout_started(&Layout::of(&repo, "out")) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        builds.stop.send_replace(true);
    });
    refresh(&fixture).await;
    stopping.await.unwrap();
    assert!(seed_failures(&fixture).await.is_empty());
    assert!(Snapshot::open(&layout).unwrap().is_none());
    let runs = fixture.recorded.seed_builds.runs.lock().unwrap().clone();
    assert_eq!(
        runs.iter().map(|run| run.whole).collect::<Vec<_>>(),
        [false]
    );
    fixture.recorded.seed_builds.stop.send_replace(false);
    refresh(&fixture).await;
    assert!(Snapshot::open(&layout).unwrap().is_some() || !native_cloning(layout.root()));
    let runs = fixture.recorded.seed_builds.runs.lock().unwrap().clone();
    assert_eq!(
        runs.iter().map(|run| run.whole).collect::<Vec<_>>(),
        [false, true]
    );
}

fn layout_started(layout: &Layout) -> bool {
    layout.worktree().join("stopped").exists()
}

#[tokio::test]
async fn a_build_whose_step_a_signal_ended_is_kept_as_cut_short() {
    let fixture = Fixture::new().await;
    let (_checkout, _repo) = seeded(&fixture, "#!/bin/sh\nkill -TERM $$\n").await;
    refresh(&fixture).await;
    let runs = fixture.recorded.seed_builds.runs.lock().unwrap().clone();
    assert_eq!(
        runs.iter().map(|run| run.whole).collect::<Vec<_>>(),
        [false]
    );
    assert!(!runs[0].oom_killed);
}

#[tokio::test]
async fn a_build_runs_in_no_process_group_once_its_step_ended() {
    let fixture = Fixture::new().await;
    let (_checkout, _repo) = seeded(&fixture, "#!/bin/sh\nexit 0\n").await;
    refresh(&fixture).await;
    let groups = fixture.recorded.seed_builds.groups.lock().unwrap().clone();
    let [Some(_), .., None] = groups.as_slice() else {
        panic!("the build's groups were {groups:?}");
    };
}

#[tokio::test]
async fn a_build_s_steps_act_with_its_task_space_s_token_at_this_daemon() {
    let fixture = Fixture::new().await;
    let script = "#!/bin/sh\necho \"token=$SHOAL_SCOPE_TOKEN state=$SHOAL_STATE_DIR\"\nexit 3\n";
    let (_, repo) = seeded(&fixture, script).await;
    refresh(&fixture).await;
    let log = fs::read_to_string(Layout::of(&repo, "out").log()).unwrap();
    let token = fixture.recorded.seed_builds.scope_token.expose();
    let state = fixture.repositories.paths.state.display();
    assert!(
        log.contains(&format!("token={token} state={state}\n")),
        "{log}"
    );
}

#[tokio::test]
async fn a_build_holds_the_exclusive_caches_it_writes_and_marks_its_steps_with_the_claim() {
    let fixture = Fixture::new().await;
    let checkout = repository(fixture.root.path(), "repo");
    let script = "#!/bin/sh\necho \"claim=$SHOAL_CACHE_CLAIM release=$RELEASE\"\necho built > \"$RELEASE/output\"\n";
    install_test_script(checkout.join("seed.sh"), script);
    let config = "[caches.release]\naccess = 'wait'\nwarm = ['./seed.sh']\n\
        [env]\nRELEASE = '{cache.release}'\n";
    fs::write(checkout.join(".shoal.toml"), config).unwrap();
    for file in ["seed.sh", ".shoal.toml"] {
        commit(&checkout, file);
    }
    let repo = fixture.register(checkout.display()).await;
    let builds = fixture.recorded.seed_builds.clone();
    *builds.cache_claim.lock().unwrap() = Some("held".to_owned().into());
    refresh(&fixture).await;
    refresh(&fixture).await;

    let asked = builds.exclusive.lock().unwrap().clone();
    assert!(
        !asked.is_empty() && asked.iter().all(|asked| asked == &["release"]),
        "{asked:?}"
    );
    let log = fs::read_to_string(Layout::of(&repo, "release").log()).unwrap();
    assert!(log.contains("claim=held release="), "{log}");
    let directories = shoal_core::caches::Layout::of(&repo).held(&["release".to_owned()]);
    let output = directories["release"].join("output");
    assert_eq!(fs::read_to_string(&output).unwrap(), "built\n", "{log}");
}

#[tokio::test]
async fn a_refresh_ends_an_earlier_daemon_s_warmings_even_of_a_dropped_cache() {
    let fixture = Fixture::new().await;
    seeded(&fixture, "#!/bin/sh\nmkdir -p out\n").await;
    let earlier = fixture.recorded.left_warmings.clone();
    *earlier.lock().unwrap() = vec!["dropped".into(), "out".into()];
    refresh(&fixture).await;
    assert_eq!(*earlier.lock().unwrap(), Vec::<String>::new());
}

/// A step that blocks reading a token from the descriptor `MAKEFLAGS`
/// names, then gives it back.
const TAKES_A_TOKEN: &str = r#"#!/bin/sh
fd=$(echo "$MAKEFLAGS" | sed -n 's/.*--jobserver-fds=\([0-9]*\),.*/\1/p')
[ -n "$fd" ] || exit 2
token=$(dd bs=1 count=1 2>/dev/null <&"$fd")
[ "$token" = "+" ] || exit 3
printf '%s' "$token" >&"$fd"
echo took-a-token
"#;

#[tokio::test]
async fn a_controlled_build_s_step_takes_the_token_the_daemon_grants() {
    let fixture = Fixture::new().await;
    let (grant, _) = tokio::sync::watch::channel(0);
    grant.send_replace(1);
    *fixture
        .recorded
        .seed_builds
        .jobserver_grants
        .lock()
        .unwrap() = Some(grant);
    let (_, repo) = seeded(&fixture, TAKES_A_TOKEN).await;
    // The build runs Git and the build script for real.
    guard_within(5 * HANG_LIMIT, "the step's token", refresh(&fixture)).await;
    let log = fs::read_to_string(Layout::of(&repo, "out").log()).unwrap();
    assert!(log.contains("took-a-token"), "{log}");
}

/// Its HEAD keeps the checkout's default branch known.
fn with_remote(checkout: &std::path::Path, mirror: &std::path::Path) {
    let parent = mirror.parent().unwrap();
    git(parent, &["init", "--bare", "-q", mirror.to_str().unwrap()]);
    git(
        checkout,
        &["remote", "add", "mirror", mirror.to_str().unwrap()],
    );
    let main = git(checkout, &["symbolic-ref", "--short", "HEAD"]);
    let tracking = format!("refs/remotes/mirror/{}", main.trim());
    git(checkout, &["update-ref", &tracking, "HEAD"]);
    git(
        checkout,
        &["symbolic-ref", "refs/remotes/mirror/HEAD", &tracking],
    );
}

#[tokio::test]
async fn a_build_s_steps_push_nothing_past_the_gate() {
    let fixture = Fixture::new().await;
    let script = "#!/bin/sh\ngit push mirror HEAD:refs/heads/from-seed\nexit 3\n";
    let (checkout, repo) = seeded(&fixture, script).await;
    let mirror = fixture.root.path().join("mirror.git");
    with_remote(&checkout, &mirror);
    refresh(&fixture).await;
    // Git hands the push to Shoal's helper, which asks the daemon; without
    // the gate it would reach the bare repository.
    let log = fs::read_to_string(Layout::of(&repo, "out").log()).unwrap();
    assert!(log.contains("git-remote-shoal"), "{log}");
    let refs = git(&mirror, &["for-each-ref"]);
    assert!(refs.is_empty(), "{refs}");
}

#[tokio::test]
async fn a_relative_git_config_of_the_seed_stays_under_the_gate() {
    let fixture = Fixture::new().await;
    let checkout = repository(fixture.root.path(), "repo");
    let script = "#!/bin/sh\necho \"marker=$(git config --get seed.marker)\"\nexit 3\n";
    install_test_script(checkout.join("seed.sh"), script);
    fs::create_dir_all(checkout.join("ci")).unwrap();
    fs::write(checkout.join("ci/gitconfig"), "[seed]\n\tmarker = kept\n").unwrap();
    fs::write(
        checkout.join(".shoal.toml"),
        format!("{SEED}[env]\nGIT_CONFIG_SYSTEM = 'ci/gitconfig'\n"),
    )
    .unwrap();
    for file in ["seed.sh", "ci/gitconfig", ".shoal.toml"] {
        commit(&checkout, file);
    }
    // A remote, whose pushes the gate takes.
    let mirror = fixture.root.path().join("mirror.git");
    with_remote(&checkout, &mirror);
    let repo = fixture.register(checkout.display()).await;
    refresh(&fixture).await;
    // The gate's config includes the step's own, which its worktree holds.
    let log = fs::read_to_string(Layout::of(&repo, "out").log()).unwrap();
    assert!(log.contains("marker=kept\n"), "{log}");
}

#[tokio::test]
async fn two_caches_warm_apart_and_one_failing_leaves_the_other_usable() {
    let fixture = Fixture::new().await;
    let checkout = repository(fixture.root.path(), "repo");
    let out = "#!/bin/sh\nmkdir -p out\ngit rev-parse HEAD > out/built\n";
    let web = "#!/bin/sh\n[ -e broken ] && exit 3\nmkdir -p web\necho web > web/built\n";
    install_test_script(checkout.join("out.sh"), out);
    install_test_script(checkout.join("web.sh"), web);
    fs::write(
        checkout.join(".shoal.toml"),
        "setup.caches = ['out', 'web']\n\
         [caches.out]\naccess = 'copy'\nwarm = ['./out.sh']\npaths = ['out']\n\
         [caches.web]\naccess = 'copy'\nwarm = ['./web.sh']\npaths = ['web']\n",
    )
    .unwrap();
    for file in ["out.sh", "web.sh", ".shoal.toml"] {
        commit(&checkout, file);
    }
    let repo = fixture.register(checkout.display()).await;
    refresh(&fixture).await;
    let layout = Layout::of(&repo, "out");
    if !native_cloning(layout.root()) {
        return assert_clone_refused(&fixture, &layout).await;
    }
    for cache in ["out", "web"] {
        let snapshot = Snapshot::open(&Layout::of(&repo, cache)).unwrap();
        assert!(snapshot.is_some(), "{cache}");
    }
    fs::write(checkout.join("broken"), "").unwrap();
    commit(&checkout, "broken");
    refresh(&fixture).await;
    let seeds = fixture.repositories.seeds();
    let progress = |cache| seeds.progress(&SeedKey::new(&repo.id, cache));
    assert_eq!(progress("web"), Some(Progress::Failed));
    assert_eq!(progress("out"), Some(Progress::Current));
    // The failed cache keeps its last good snapshot, and a new worktree
    // takes both caches' outputs.
    let workspace = start(&fixture, &repo, "feature").await;
    let read = |path: &str| fs::read_to_string(workspace.path.join(path)).unwrap();
    let tip = git(&checkout, &["rev-parse", "main"]);
    assert_eq!(read("out/built"), tip);
    assert_eq!(read("web/built"), "web\n");
}

#[tokio::test]
async fn a_refresh_removes_the_seed_of_earlier_releases_and_of_dropped_caches() {
    let fixture = Fixture::new().await;
    let (checkout, repo) = seeded(&fixture, "#!/bin/sh\nmkdir -p out\n").await;
    let seeds = SeedDir::of(&repo);
    let earlier = seeds.earlier();
    earlier.claim().unwrap();
    fs::create_dir_all(earlier.snapshot().join("outputs/out")).unwrap();
    fs::write(earlier.log(), "log").unwrap();
    let dropped = Layout::of(&repo, "dropped");
    dropped.claim().unwrap();
    fs::write(dropped.log(), "log").unwrap();
    refresh(&fixture).await;
    assert!(!earlier.snapshot().exists() && !earlier.log().exists());
    assert!(!dropped.root().exists());
    let layout = Layout::of(&repo, "out");
    assert!(layout.log().exists());
    // Without a cache that warms, the whole seed directory goes.
    fs::write(checkout.join(".shoal.toml"), "").unwrap();
    commit(&checkout, ".shoal.toml");
    refresh(&fixture).await;
    assert!(!seeds.root().exists());
}
