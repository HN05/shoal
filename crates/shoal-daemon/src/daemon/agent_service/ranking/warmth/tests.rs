use std::time::Duration;

use super::*;
use crate::daemon::test_support::global_config;

/// A repository whose worktrees start from `target` without a limit and from
/// `frontend` within 30 seconds.
fn settings() -> Settings {
    let config = global_config(
        "setup.caches = ['target', { name = 'frontend', patience = '30s' }]\n\
         [caches.target]\naccess = 'copy'\nwarm = ['true']\npaths = ['target']\n\
         [caches.frontend]\nwarm = ['true']\n",
    );
    let settings = config.resolve(&Default::default()).unwrap();
    [("repo".into(), Some(settings))].into_iter().collect()
}

fn consumer(repository: &str, needs: Needs) -> Consumer {
    Consumer {
        entry: String::from("entry").into(),
        repository: repository.into(),
        since: UnixTime::from_seconds(10),
        needs,
        behind: Vec::new(),
    }
}

fn demand(cache: &str, limit: Option<u64>) -> Demand {
    Demand {
        cache: cache.into(),
        limit: limit.map(Duration::from_secs),
    }
}

#[test]
fn a_launch_needs_the_caches_its_worktree_starts_from_at_its_revision() {
    let caches = || vec![demand("target", None), demand("frontend", Some(30))];
    let at = |revision| demanded(&consumer("repo", Needs::Worktree(revision)), &settings());
    assert_eq!(
        at(SeededRevision::DefaultBranch),
        Demanded::Open(caches(), None, WorkPlace::Host)
    );
    assert_eq!(
        at(SeededRevision::Named("release".into())),
        Demanded::Open(caches(), Some("release".into()), WorkPlace::Host)
    );
}

#[test]
fn a_launch_in_preparation_awaits_what_its_preparation_does() {
    let awaited = vec![AwaitedWarming {
        cache: "target".into(),
        until: None,
    }];
    let preparing = consumer("repo", Needs::Preparing(awaited.clone()));
    assert_eq!(
        demanded(&preparing, &settings()),
        Demanded::Awaited(awaited)
    );
}

#[test]
fn work_awaits_the_warming_that_holds_its_cache_without_a_limit() {
    let warming = |cache: &str, until| AwaitedWarming {
        cache: cache.into(),
        until,
    };
    let until = Some(UnixTime::from_seconds(40));
    let awaited = vec![warming("target", until), warming("release", until)];
    assert_eq!(
        with_holders(awaited, vec![warming("release", None)]),
        [warming("target", until), warming("release", None)]
    );
}

#[test]
fn a_ci_job_waits_for_no_warming_by_default() {
    let job = Needs::Job {
        commit: "abc".into(),
        place: WorkPlace::JobContainers,
    };
    assert_eq!(
        demanded(&consumer("repo", job), &settings()),
        Demanded::Open(
            vec![demand("target", Some(0)), demand("frontend", Some(0))],
            Some("abc".into()),
            WorkPlace::JobContainers
        )
    );
}

#[test]
fn a_repository_whose_settings_do_not_resolve_holds_no_launch() {
    let launch = consumer("other", Needs::Worktree(SeededRevision::DefaultBranch));
    assert_eq!(
        demanded(&launch, &settings()),
        Demanded::Open(Vec::new(), None, WorkPlace::Host)
    );
}

#[test]
fn a_command_needs_the_caches_it_names_at_its_commit() {
    let needs = CacheNeeds::Command {
        demands: vec![demand("target", Some(5))],
        revision: Some("abc".into()),
    };
    assert_eq!(
        demanded(&consumer("repo", Needs::Named(needs)), &settings()),
        Demanded::Open(
            vec![demand("target", Some(5))],
            Some("abc".into()),
            WorkPlace::Host
        )
    );
}

#[test]
fn a_warming_needs_the_newest_outputs_of_the_caches_it_names() {
    let needs = CacheNeeds::Warming(vec![demand("target", None)]);
    assert_eq!(
        demanded(&consumer("repo", Needs::Named(needs)), &settings()),
        Demanded::Newest(vec![demand("target", None)])
    );
}
