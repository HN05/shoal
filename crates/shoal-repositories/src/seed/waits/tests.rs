use shoal_core::test_support::stalls;
use shoal_daemon_base::seed_starts::SeedStart;
use std::{
    collections::HashSet,
    fs,
    time::{Duration, Instant},
};

use shoal_core::{
    presets::Preset,
    test_support::{commit, install_test_script, native_cloning, repository},
};
use shoal_protocol::{model::Repository, protocol::Exit, time::UnixTime};
use shoal_schedule::warmth::Demand;

use super::{Consumer, DECISION_LIFETIME, Demands, SeedWaits, WorkPlace, awaits_build};
use crate::{
    Repositories,
    seed::{build::Build, state::SeedKey},
    stand_in::Fixture,
};

fn changed(files: &[&str]) -> HashSet<String> {
    files.iter().map(|file| (*file).to_owned()).collect()
}

#[test]
fn work_waits_only_for_a_build_that_brings_build_inputs_no_snapshot_has() {
    let cargo = Build::Preset(Preset::Cargo);
    let lock = changed(&["Cargo.lock", "src/lib.rs"]);
    let code = changed(&["src/lib.rs"]);
    let cases = [
        // The pending build has its inputs, and no snapshot does.
        (vec![lock.clone()], code.clone(), true),
        // A snapshot has them already.
        (vec![lock.clone(), code.clone()], code.clone(), false),
        // The pending build lacks them too, so waiting gains nothing.
        (vec![lock.clone()], lock.clone(), false),
        // Without a snapshot, a build with its inputs is worth the wait.
        (vec![], code.clone(), true),
    ];
    for (from_snapshots, from_pending, expected) in cases {
        let awaits = awaits_build(&cargo, &from_snapshots, &from_pending);
        assert_eq!(awaits, expected, "{from_snapshots:?} {from_pending:?}");
    }
    // A command of the repository's own names no build inputs, so its
    // work waits only while no snapshot exists.
    let script = Build::Command(vec!["seed.sh".into()]);
    assert!(awaits_build(&script, &[], &lock));
    assert!(!awaits_build(&script, std::slice::from_ref(&lock), &lock));
}

fn seed() -> SeedKey {
    SeedKey::new(&"repo".into(), "out")
}

fn consumer(revision: &str) -> Consumer {
    (seed(), Some(revision.to_owned()), WorkPlace::Host)
}

#[test]
fn a_decision_stands_until_its_seed_moves_on_and_is_then_due_again() {
    let mut waits = SeedWaits::default();
    let now = Instant::now();
    assert_eq!(waits.lookup(consumer("a"), now), None);
    let due = waits.take_due();
    assert_eq!(due, [(consumer("a"), 0)]);
    // An undecided consumer waits already.
    assert!(!waits.record(consumer("a"), (0, now), true));
    assert_eq!(waits.lookup(consumer("a"), now), Some(true));
    assert!(!waits.has_due());

    waits.forget(&seed());
    // The stale decision answers meanwhile.
    assert_eq!(waits.lookup(consumer("a"), now), Some(true));
    let due = waits.take_due();
    assert_eq!(due, [(consumer("a"), 1)]);
    // A decision made under a generation that moved on is due again.
    waits.forget(&seed());
    assert!(!waits.record(consumer("a"), (1, now), false));
    assert_eq!(waits.take_due(), [(consumer("a"), 2)]);
    assert!(waits.record(consumer("a"), (2, now), false));
    assert_eq!(waits.lookup(consumer("a"), now), Some(false));
}

#[test]
fn a_decision_is_due_again_once_it_outlives_its_lifetime() {
    let mut waits = SeedWaits::default();
    let decided = Instant::now();
    waits.lookup(consumer("a"), decided);
    waits.take_due();
    waits.record(consumer("a"), (0, decided), false);

    let soon = decided + DECISION_LIFETIME / 2;
    assert_eq!(waits.lookup(consumer("a"), soon), Some(false));
    assert!(!waits.has_due());
    // A named revision may have moved by then.
    let later = decided + DECISION_LIFETIME;
    assert_eq!(waits.lookup(consumer("a"), later), Some(false));
    assert_eq!(waits.take_due(), [(consumer("a"), 0)]);
}

#[test]
fn a_consumer_nobody_looked_up_for_a_generation_is_forgotten() {
    let mut waits = SeedWaits::default();
    let now = Instant::now();
    waits.lookup(consumer("old"), now);
    waits.take_due();
    waits.record(consumer("old"), (0, now), true);
    waits.forget(&seed());
    waits.forget(&seed());
    assert_eq!(waits.lookup(consumer("old"), now), None);
}

/// Warms the copy cache `out`, whose snapshots keep `path`.
fn seeding(path: &str) -> String {
    format!(
        "setup.caches = ['out']\n[caches.out]\naccess = 'copy'\nwarm = ['./seed.sh']\npaths = ['{path}']\n"
    )
}

async fn script_seeded(fixture: &Fixture) -> Repository {
    let checkout = repository(fixture.root.path(), "repo");
    install_test_script(checkout.join("seed.sh"), "#!/bin/sh\nmkdir -p out\n");
    let config = seeding("out");
    fs::write(checkout.join(".shoal.toml"), config).unwrap();
    for file in ["seed.sh", ".shoal.toml"] {
        commit(&checkout, file);
    }
    fixture.register(checkout.display()).await
}

/// The caches whose pending build work at the default branch in `place`, which
/// needs `out` without a limit, waits for.
fn awaited(repositories: &Repositories, repo: &Repository, place: WorkPlace) -> Vec<String> {
    awaited_within(repositories, repo, (None, Duration::ZERO), place)
}

/// [`awaited`] of work that waits at most `limit` and has waited `waited`.
fn awaited_within(
    repositories: &Repositories,
    repo: &Repository,
    (limit, waited): (Option<Duration>, Duration),
    place: WorkPlace,
) -> Vec<String> {
    let since = UnixTime::from_seconds(10);
    let caches = [Demand {
        cache: "out".into(),
        limit,
    }];
    let demands = Demands {
        caches: &caches,
        since,
        now: since + waited,
    };
    let awaited = repositories.awaited_seed_builds(&repo.id, &demands, (None, place));
    awaited.into_iter().map(|awaited| awaited.cache).collect()
}

/// The caches whose pending build a warming that needs `out` waits for.
fn warming_awaits(repositories: &Repositories, repo: &Repository) -> Vec<String> {
    let caches = [Demand {
        cache: "out".into(),
        limit: None,
    }];
    let now = UnixTime::from_seconds(10);
    let demands = Demands {
        caches: &caches,
        since: now,
        now,
    };
    let awaited = repositories.awaited_by_warming(&repo.id, &demands);
    awaited.into_iter().map(|awaited| awaited.cache).collect()
}

/// A `warm` command names no build inputs, so any snapshot has them.
#[tokio::test]
async fn only_a_warming_waits_for_a_seed_build_where_a_snapshot_has_the_build_inputs() {
    let fixture = Fixture::new().await;
    if !native_cloning(fixture.root.path()) {
        return;
    }
    let repo = script_seeded(&fixture).await;
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    repositories.refresh_seeds(daemon).await;
    fs::write(repo.path.join("other"), "moved").unwrap();
    commit(&repo.path, "other");
    let builds = fixture.recorded.seed_builds.clone();
    let asked = builds.runs.lock().unwrap().len();
    builds.hold(&repo.id);
    let checking = async {
        builds.asked_for(asked + 1).await;
        awaited(repositories, &repo, WorkPlace::Host);
        repositories.decide_seed_waits(daemon).await;
        let command = awaited(repositories, &repo, WorkPlace::Host);
        let warming = warming_awaits(repositories, &repo);
        builds.release(&repo.id);
        (command, warming)
    };
    let ((), (command, warming)) = tokio::join!(repositories.refresh_seeds(daemon), checking);
    assert!(command.is_empty());
    assert_eq!(warming, ["out"]);
}

#[tokio::test]
async fn work_waits_for_the_first_seed_build_until_it_ends() {
    let fixture = Fixture::new().await;
    let repo = script_seeded(&fixture).await;
    let repositories = &fixture.repositories;
    assert!(
        awaited(repositories, &repo, WorkPlace::Host).is_empty(),
        "no build waits"
    );

    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&repo.id);
    let checking = async {
        builds.asked_for(1).await;
        assert_eq!(
            awaited(repositories, &repo, WorkPlace::Host),
            ["out"],
            "undecided"
        );
        assert_eq!(warming_awaits(repositories, &repo), ["out"]);
        let within = |waited| {
            let patience = (Some(Duration::from_secs(30)), Duration::from_secs(waited));
            awaited_within(repositories, &repo, patience, WorkPlace::Host)
        };
        assert_eq!(within(29), ["out"], "its patience lasts");
        assert!(within(30).is_empty(), "its patience ended");
        assert!(!repositories.decide_seed_waits(&*fixture.daemon).await);
        assert_eq!(
            awaited(repositories, &repo, WorkPlace::Host),
            ["out"],
            "no snapshot"
        );
        builds.release(&repo.id);
    };
    tokio::join!(repositories.refresh_seeds(&*fixture.daemon), checking);
    // Built, or failed where the filesystem cannot clone: either way no
    // build is pending.
    assert!(awaited(repositories, &repo, WorkPlace::Host).is_empty());
}

#[tokio::test]
async fn work_waits_only_for_a_seed_build_where_it_would_start_from_it() {
    let fixture = Fixture::new().await;
    let repo = script_seeded(&fixture).await;
    let repositories = &fixture.repositories;
    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&repo.id);
    let checking = async {
        builds.asked_for(1).await;
        for place in [WorkPlace::Host, WorkPlace::JobContainers] {
            awaited(repositories, &repo, place);
        }
        repositories.decide_seed_waits(&*fixture.daemon).await;
        let awaits = |place| awaited(repositories, &repo, place);
        let awaits = (awaits(WorkPlace::Host), awaits(WorkPlace::JobContainers));
        builds.release(&repo.id);
        awaits
    };
    let ((), awaits) = tokio::join!(repositories.refresh_seeds(&*fixture.daemon), checking);
    // The seed builds on the host, whose snapshots no job in its
    // workspace's containers starts from.
    assert_eq!(awaits, (vec!["out".to_owned()], Vec::new()));
}

#[tokio::test]
async fn a_new_worktree_waits_for_the_first_seed_build_before_it_takes_a_snapshot() {
    let fixture = Fixture::new().await;
    let repo = script_seeded(&fixture).await;
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let workspace = fixture.record_workspace(&repo, "new", None).await;
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    let settings = settings.unwrap();

    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&repo.id);
    let preparing = async {
        builds.asked_for(1).await;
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
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::select! {
            () = &mut applying => panic!("the worktree did not wait for the seed build"),
            () = waiting => {}
        }
        builds.release(&repo.id);
        applying.await;
    };
    tokio::join!(repositories.refresh_seeds(daemon), preparing);

    assert!(
        repositories
            .prepares_for_seed_build(&workspace.id)
            .is_empty()
    );
    if native_cloning(fixture.root.path()) {
        assert!(
            workspace.path.join("out").is_dir(),
            "it took the new snapshot"
        );
    }
}

#[tokio::test]
async fn a_new_worktree_waits_for_the_pending_builds_of_all_its_caches_together() {
    let fixture = Fixture::new().await;
    let checkout = repository(fixture.root.path(), "repo");
    install_test_script(checkout.join("seed.sh"), "#!/bin/sh\nmkdir -p out web\n");
    let config = "setup.caches = ['out', 'web']\n\
                  [caches.out]\naccess = 'copy'\nwarm = ['./seed.sh']\npaths = ['out']\n\
                  [caches.web]\naccess = 'copy'\nwarm = ['./seed.sh']\npaths = ['web']\n";
    fs::write(checkout.join(".shoal.toml"), config).unwrap();
    for file in ["seed.sh", ".shoal.toml"] {
        commit(&checkout, file);
    }
    let repo = fixture.register(checkout.display()).await;
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let workspace = fixture.record_workspace(&repo, "new", None).await;
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    let settings = settings.unwrap();

    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&repo.id);
    let preparing = async {
        builds.asked_for(2).await;
        let applying = repositories.apply_seed(
            daemon,
            &repo,
            &workspace,
            &settings,
            SeedStart::AfterPendingBuild,
        );
        tokio::pin!(applying);
        let waiting = async {
            loop {
                let awaited = repositories.prepares_for_seed_build(&workspace.id);
                if !awaited.is_empty() {
                    return awaited;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let awaited = tokio::select! {
            () = &mut applying => panic!("the worktree did not wait for the seed builds"),
            awaited = waiting => awaited,
        };
        builds.release(&repo.id);
        applying.await;
        awaited
    };
    let ((), awaited) = tokio::join!(repositories.refresh_seeds(daemon), preparing);

    // Ranking promotes every build the worktree waits for, not one at a time.
    let caches: Vec<_> = awaited.iter().map(|awaited| &*awaited.cache).collect();
    assert_eq!(caches, ["out", "web"]);
    assert!(
        repositories
            .prepares_for_seed_build(&workspace.id)
            .is_empty()
    );
}

#[tokio::test]
async fn a_new_worktree_starts_once_its_patience_ends() {
    let fixture = Fixture::new().await;
    let checkout = repository(fixture.root.path(), "repo");
    install_test_script(checkout.join("seed.sh"), "#!/bin/sh\nmkdir -p out\n");
    let config = seeding("out").replace("['out']\n[", "[{ name = 'out', patience = '1s' }]\n[");
    fs::write(checkout.join(".shoal.toml"), config).unwrap();
    for file in ["seed.sh", ".shoal.toml"] {
        commit(&checkout, file);
    }
    let repo = fixture.register(checkout.display()).await;
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let workspace = fixture.record_workspace(&repo, "impatient", None).await;
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    let settings = settings.unwrap();

    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&repo.id);
    let preparing = async {
        builds.asked_for(1).await;
        let start = SeedStart::AfterPendingBuild;
        let applying = repositories.apply_seed(daemon, &repo, &workspace, &settings, start);
        let applied = stalls::within(stalls::HANG_LIMIT, applying).await;
        builds.release(&repo.id);
        applied.expect("the worktree waited past its patience");
    };
    tokio::join!(repositories.refresh_seeds(daemon), preparing);

    assert!(!workspace.path.join("out").exists(), "it took no seed");
}

#[tokio::test]
async fn a_new_worktree_starts_once_an_exit_waits_for_its_preparation() {
    let fixture = Fixture::new().await;
    let repo = script_seeded(&fixture).await;
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let workspace = fixture.record_workspace(&repo, "new", None).await;
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    let settings = settings.unwrap();

    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&repo.id);
    let preparing = async {
        builds.asked_for(1).await;
        let start = SeedStart::AfterPendingBuild;
        let applying = repositories.apply_seed(daemon, &repo, &workspace, &settings, start);
        tokio::pin!(applying);
        let waiting = async {
            while repositories
                .prepares_for_seed_build(&workspace.id)
                .is_empty()
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::select! {
            () = &mut applying => panic!("the worktree did not wait for the seed build"),
            () = waiting => {}
        }
        let _exit = repositories.gates.hold_back(Exit::Restart);
        let applied = stalls::within(stalls::HANG_LIMIT, applying).await;
        builds.release(&repo.id);
        applied.expect("the worktree went on waiting for a build the exit holds back");
    };
    tokio::join!(repositories.refresh_seeds(daemon), preparing);

    assert!(!workspace.path.join("out").exists(), "it took no seed");
}

#[tokio::test]
async fn a_new_worktree_whose_settings_the_pending_build_cannot_suit_starts_at_once() {
    let fixture = Fixture::new().await;
    let repo = script_seeded(&fixture).await;
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let workspace = fixture.record_workspace(&repo, "elsewhere", None).await;
    let config = seeding("elsewhere");
    fs::write(workspace.path.join(".shoal.toml"), config).unwrap();
    commit(&workspace.path, ".shoal.toml");
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    let settings = settings.unwrap();

    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&repo.id);
    let preparing = async {
        builds.asked_for(1).await;
        let applying = repositories.apply_seed(
            daemon,
            &repo,
            &workspace,
            &settings,
            SeedStart::AfterPendingBuild,
        );
        let applied = stalls::within(stalls::HANG_LIMIT, applying).await;
        builds.release(&repo.id);
        applied.expect("the worktree waited for a build it could not use");
    };
    tokio::join!(repositories.refresh_seeds(daemon), preparing);
}

#[tokio::test]
async fn a_new_worktree_that_waits_for_no_build_starts_at_once() {
    let fixture = Fixture::new().await;
    let repo = script_seeded(&fixture).await;
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let workspace = fixture.record_workspace(&repo, "held", None).await;
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    let settings = settings.unwrap();

    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&repo.id);
    let preparing = async {
        builds.asked_for(1).await;
        let applying =
            repositories.apply_seed(daemon, &repo, &workspace, &settings, SeedStart::AtOnce);
        let applied = stalls::within(stalls::HANG_LIMIT, applying).await;
        builds.release(&repo.id);
        applied
    };
    let ((), applied) = tokio::join!(repositories.refresh_seeds(daemon), preparing);

    applied.expect("the worktree waited for the pending build");
}

#[tokio::test]
async fn a_new_worktree_whose_agent_starts_at_once_waits_for_no_build() {
    let fixture = Fixture::new().await;
    let repo = script_seeded(&fixture).await;
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let workspace = fixture.record_workspace(&repo, "now", None).await;
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    let settings = settings.unwrap();
    let at_once = &fixture.recorded.asked_at_once;
    at_once.lock().unwrap().push(workspace.id.clone());

    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&repo.id);
    let preparing = async {
        builds.asked_for(1).await;
        let applying = repositories.apply_seed(
            daemon,
            &repo,
            &workspace,
            &settings,
            SeedStart::AfterPendingBuild,
        );
        let applied = stalls::within(stalls::HANG_LIMIT, applying).await;
        builds.release(&repo.id);
        applied.expect("the worktree waited for the pending build");
    };
    tokio::join!(repositories.refresh_seeds(daemon), preparing);
}

#[tokio::test]
async fn a_removal_ends_the_seed_wait_of_a_new_worktree() {
    let fixture = Fixture::new().await;
    let repo = script_seeded(&fixture).await;
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let workspace = fixture.record_workspace(&repo, "removed", None).await;
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    let settings = settings.unwrap();

    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&repo.id);
    let preparing = async {
        builds.asked_for(1).await;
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
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::select! {
            () = &mut applying => panic!("the worktree did not wait for the seed build"),
            () = waiting => {}
        }
        repositories.stop_seed_wait(&workspace.id);
        let applied = stalls::within(stalls::HANG_LIMIT, applying).await;
        builds.release(&repo.id);
        applied.expect("the removal did not end the seed wait");
    };
    tokio::join!(repositories.refresh_seeds(daemon), preparing);

    assert!(
        repositories
            .prepares_for_seed_build(&workspace.id)
            .is_empty()
    );
    assert!(!workspace.path.join("out").exists(), "it took no seed");
}

#[tokio::test]
async fn a_removal_before_the_seed_wait_begins_ends_it_too() {
    let fixture = Fixture::new().await;
    let repo = script_seeded(&fixture).await;
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let workspace = fixture.record_workspace(&repo, "removed", None).await;
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    let settings = settings.unwrap();

    let builds = fixture.recorded.seed_builds.clone();
    builds.hold(&repo.id);
    let preparing = async {
        builds.asked_for(1).await;
        repositories.stop_seed_wait(&workspace.id);
        let applying = repositories.apply_seed(
            daemon,
            &repo,
            &workspace,
            &settings,
            SeedStart::AfterPendingBuild,
        );
        let applied = stalls::within(stalls::HANG_LIMIT, applying).await;
        builds.release(&repo.id);
        applied.expect("the earlier removal did not end the seed wait");
    };
    tokio::join!(repositories.refresh_seeds(daemon), preparing);

    assert!(!workspace.path.join("out").exists(), "it took no seed");
}
