use shoal_core::test_support::{copy_test_binary, isolate, spawn_marked_child, stalls::guard};
use shoal_schedule::exclusive::WhenBusy;

use super::*;
use crate::{
    cache_claims::Claimant,
    queue::state::{Measured, MeasuredKind, OneShotAdmission, Serving},
    stand_in::Fixture,
};
use shoal_protocol::runs::CommandKey;

fn wait(cache: &str) -> Need<String> {
    Need {
        cache: cache.into(),
        when_busy: WhenBusy::Wait,
    }
}

fn request(repository: &str, claimant: Claimant, needs: &[Need<String>]) -> Request {
    Request {
        repository: repository.into(),
        claimant,
        needs: needs.to_vec(),
    }
}

fn warming(cache: &str) -> Request {
    let claimant = Claimant::Warming(cache.into());
    request("repo", claimant, &[wait(cache)])
}

fn command(repository: &str, needs: &[Need<String>]) -> Request {
    request(repository, Claimant::Space(None), needs)
}

async fn claimed(fixture: &Fixture, request: Request) -> CacheClaimId {
    let claim = (fixture.agents.store)
        .write(move |tx| Ok(cache_claims::claim(tx, &request)))
        .await;
    claim.unwrap().unwrap().id
}

fn busy(cache: &str, holder: CacheHolder) -> BusyCache {
    BusyCache {
        cache: cache.into(),
        holder,
    }
}

#[tokio::test]
async fn work_waits_for_the_holder_and_for_work_ahead_in_its_own_repository() {
    let fixture = Fixture::new().await;
    claimed(&fixture, warming("docs")).await;
    let id = |id: &str| QueueEntryId::from(id.to_owned());
    let waiting = [
        (
            id("both"),
            command("repo", &[wait("docs"), wait("release")]),
        ),
        (id("behind"), command("repo", &[wait("release")])),
        (id("elsewhere"), command("other", &[wait("docs")])),
    ];
    let warming = CacheHolder::Warming {
        cache: "docs".into(),
    };
    let expected = [
        (id("both"), vec![busy("docs", warming)]),
        (id("behind"), vec![busy("release", CacheHolder::WorkAhead)]),
    ]
    .map(|(id, caches)| (id, HeldBy::CachesBusy { caches }));
    assert_eq!(holds(&fixture.agents.store.state(), &waiting), expected);
}

/// A step an earlier daemon's warming left, marked with its claim.
fn left_step(dir: &std::path::Path, claim: &CacheClaimId) -> tokio::process::Child {
    let program = dir.join("step");
    copy_test_binary(&program);
    let mut command = tokio::process::Command::new(program);
    isolate(command.as_std_mut(), dir);
    command
        .args(["--exact", "helper_tests::run_until_stopped", "--ignored"])
        .env(crate::env::CACHE_CLAIM, claim.as_str());
    spawn_marked_child(&mut command)
}

#[tokio::test]
async fn an_earlier_warming_s_caches_are_released_once_its_steps_are_gone() {
    let fixture = Fixture::new().await;
    let claim = claimed(&fixture, warming("release")).await;
    fixture.agents.take_over_cache_claims().await.unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut step = left_step(root.path(), &claim);
    let repository = RepositoryId::from("repo");

    assert_eq!(fixture.agents.left_warmings(&repository), ["release"]);

    fixture.agents.end_left_warmings(&repository, "release");
    let released = async {
        while !fixture.agents.cache_claims_in(&repository).is_empty() {
            fixture.agents.release_ended_claims().await.unwrap();
        }
    };
    guard("the release of the earlier warming's cache", released).await;
    let stopped = guard("the earlier warming's step to stop", step.wait()).await;
    assert!(!stopped.unwrap().success());
}

#[tokio::test]
async fn a_daemon_that_starts_releases_only_what_registered_nothing() {
    let fixture = Fixture::new().await;
    claimed(&fixture, command("repo", &[wait("release")])).await;
    let warming = claimed(&fixture, warming("docs")).await;
    fixture.agents.take_over_cache_claims().await.unwrap();
    let claims = fixture.agents.cache_claims_in(&"repo".into());
    assert_eq!(claims, HashSet::from([warming]));
}

/// Ask for admission of the command `name` of the space `space`, with these
/// needs.
fn asks<'a>(
    fixture: &'a Fixture,
    (name, space): (&str, &str),
    needs: &[Need<String>],
) -> OneShotAdmission<'a> {
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named(name.into())),
        estimate: None,
        per_job: None,
        needs: Default::default(),
        exclusive: needs.to_vec(),
    };
    let serving = Serving {
        space: space.into(),
        queued_after: 0,
    };
    let queue = &fixture.agents.agent_queue;
    queue.request_measured(&"repo".into(), Some(serving), measured, false, |_| {})
}

#[tokio::test]
async fn a_command_that_two_starts_admit_at_once_keeps_its_cache() {
    let fixture = Fixture::new().await;
    let agents = &fixture.agents;
    let scratch = Need {
        cache: "scratch".into(),
        when_busy: WhenBusy::Temporary,
    };
    let run = asks(&fixture, ("test", "space"), &[scratch]);
    let id = run.id();
    let (dispatched, by_hand) = tokio::join!(
        agents.admit_claiming(&id, AgentQueue::admit_oneshot),
        agents.admit_claiming(&id, AgentQueue::start_oneshot),
    );
    let mut admitted = [dispatched.unwrap(), by_hand.unwrap()];
    admitted.sort();
    assert_eq!(admitted, [Some(false), Some(true)]);

    agents.release_ended_claims().await.unwrap();
    let claim = run.claim().unwrap();
    assert_eq!(
        agents.cache_claims_in(&"repo".into()),
        HashSet::from([claim])
    );
    let held = cache_claims::held(&agents.store.state(), &"repo".into());
    assert_eq!(held, HashSet::from(["scratch".to_owned()]));
}

#[tokio::test]
async fn a_command_that_waits_for_a_cache_ranks_the_command_that_holds_it() {
    let fixture = Fixture::new().await;
    let agents = &fixture.agents;
    let holder = asks(&fixture, ("release", "low"), &[wait("docs")]);
    let id = holder.id();
    let admitted = agents.admit_claiming(&id, AgentQueue::admit_oneshot);
    assert_eq!(admitted.await.unwrap(), Some(true));
    let waiter = asks(&fixture, ("test", "high"), &[wait("docs")]);
    let _elsewhere = asks(&fixture, ("test", "high"), &[wait("other")]);

    let waits = agents.command_waits();
    let [cache] = &waits[..] else {
        panic!("{waits:?}");
    };
    assert_eq!(
        (&cache.waiter.id, &cache.holder.id),
        (&waiter.id(), &holder.id())
    );
    assert_eq!(cache.dependency, Dependency::Cache);
    drop(waiter);
    assert!(agents.command_waits().is_empty());
}
