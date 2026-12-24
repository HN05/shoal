use shoal_core::test_support::stalls::guard;
use std::{sync::Arc, time::Duration};

use super::*;
use crate::{
    keep_awake::{Applying, Lock},
    stand_in::Fixture,
};

/// What a new daemon follows: the caffeine the store records.
async fn restart(agents: &Agents) {
    agents.caffeine.standing.send_replace(None);
    agents.keep_caffeine().await.unwrap();
}

#[tokio::test]
async fn a_caffeine_holds_through_a_restart_until_the_machine_wakes() {
    let fixture = Fixture::with_config("[machine]\nkeep_awake = 'finish'\n").await;
    let agents = &fixture.agents;
    let caffeine = agents
        .caffeinate(KeepAwake::Off, CaffeineEnd::NextWake)
        .await
        .unwrap();
    assert_eq!(agents.keep_awake(), KeepAwake::Off);
    restart(agents).await;
    assert_eq!(agents.caffeine(), Some(caffeine));
    agents.caffeine_woke().await;
    assert_eq!(agents.keep_awake(), KeepAwake::Finish);
    restart(agents).await;
    assert_eq!(agents.caffeine(), None);
}

#[tokio::test]
async fn a_caffeine_with_a_time_outlasts_a_wake_until_then() {
    let fixture = Fixture::new().await;
    let agents = &fixture.agents;
    let mut following = Following::new(agents);
    let later = UnixTime::now() + Duration::from_secs(3600);
    let caffeine = agents
        .caffeinate(KeepAwake::Always, CaffeineEnd::At(later))
        .await
        .unwrap();
    agents.caffeine_woke().await;
    assert_eq!(
        following.current(agents).await.map(|s| s.caffeine),
        Some(caffeine)
    );
    agents
        .caffeinate(KeepAwake::Always, CaffeineEnd::At(UnixTime::EPOCH))
        .await
        .unwrap();
    assert_eq!(following.current(agents).await, None);
    restart(agents).await;
    assert_eq!(agents.caffeine(), None);
}

#[tokio::test]
async fn a_replaced_caffeines_end_leaves_the_new_one_of_the_same_second() {
    let fixture = Fixture::new().await;
    let agents = &fixture.agents;
    let mut following = Following::new(agents);
    agents
        .caffeinate(KeepAwake::Off, CaffeineEnd::NextWake)
        .await
        .unwrap();
    let first = following.current(agents).await.unwrap();
    let second = agents
        .caffeinate(KeepAwake::Off, CaffeineEnd::NextWake)
        .await
        .unwrap();
    agents.end_caffeine(first, Ended::Due).await;
    assert_eq!(agents.caffeine(), Some(second));
    restart(agents).await;
    assert_eq!(agents.caffeine(), Some(second));
}

#[tokio::test]
async fn a_caffeine_answers_once_the_keep_awake_loop_applied_it() {
    let fixture = Fixture::new().await;
    let agents = fixture.agents.clone();
    // A pass of the loop under the config's level is under way.
    agents.applied.0.send_replace(Some(Applying {
        generation: None,
        lock: Lock::None,
    }));
    let mut standing = agents.caffeine.standing.subscribe();
    let off = tokio::spawn({
        let agents = agents.clone();
        async move {
            agents
                .caffeinate(KeepAwake::Off, CaffeineEnd::NextWake)
                .await
        }
    });
    let generation = guard("the standing caffeine", standing.wait_for(Option::is_some))
        .await
        .unwrap()
        .unwrap()
        .generation;
    // That pass ends, applying what it read before the caffeine.
    let before = Applying {
        generation: None,
        lock: Lock::None,
    };
    agents.applied.0.send_replace(Some(before));
    assert!(!off.is_finished(), "it answered before the loop applied it");
    let applying = Applying {
        generation: Some(generation),
        lock: Lock::None,
    };
    agents.applied.0.send_replace(Some(applying));
    off.await.unwrap().unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_caffeine_the_loop_does_not_apply_in_time_fails() {
    let fixture = Fixture::new().await;
    let agents = &fixture.agents;
    // A loop runs, but its pass never ends.
    agents.applied.0.send_replace(Some(Applying {
        generation: None,
        lock: Lock::None,
    }));
    let failed = agents
        .caffeinate(KeepAwake::Off, CaffeineEnd::NextWake)
        .await;
    assert!(failed.is_err());
    // The caffeine stays recorded, for the loop's next pass.
    assert_eq!(agents.keep_awake(), KeepAwake::Off);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_caffeine_waits_for_a_starting_loop_to_apply_it() {
    let fixture = Fixture::with_config("[machine]\nkeep_awake = 'work'\n").await;
    let agents = fixture.agents.clone();
    // Hold the agents' lock, which the loop's first pass reads its work
    // under, so that pass stays open until released.
    let (held, holding) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let released = std::sync::Mutex::new(released);
    let holder = tokio::spawn({
        let agents = agents.clone();
        async move {
            (agents.executions)
                .with_agents(|_| {
                    held.send(()).unwrap();
                    released.lock().unwrap().recv().ok();
                })
                .await
        }
    });
    tokio::task::spawn_blocking(move || holding.recv())
        .await
        .unwrap()
        .unwrap();
    let mut applied = agents.applied.0.subscribe();
    let daemon: Arc<dyn crate::daemon::Daemon> = fixture.daemon.clone();
    let looping = tokio::spawn(crate::keep_awake::run(agents.clone(), daemon));
    // The loop counts as running before its first pass ends.
    let started = applied.wait_for(Option::is_some);
    guard("the loop's running mark before its first pass", started)
        .await
        .unwrap();
    let mut standing = agents.caffeine.standing.subscribe();
    let off = tokio::spawn({
        let agents = agents.clone();
        async move {
            agents
                .caffeinate(KeepAwake::Off, CaffeineEnd::NextWake)
                .await
        }
    });
    let generation = guard("the standing caffeine", standing.wait_for(Option::is_some))
        .await
        .unwrap()
        .unwrap()
        .generation;
    assert!(
        !off.is_finished(),
        "it answered while the first pass was open"
    );
    release.send(()).unwrap();
    holder.await.unwrap();
    off.await.unwrap().unwrap();
    let applying = *agents.applied.0.borrow();
    assert!(applying.is_some_and(|applying| applying.generation >= Some(generation)));
    looping.abort();
}

#[tokio::test]
async fn a_wake_leaves_a_caffeine_requested_while_it_ends_the_last() {
    let fixture = Fixture::new().await;
    let agents = fixture.agents.clone();
    let before = agents
        .caffeinate(KeepAwake::Off, CaffeineEnd::NextWake)
        .await
        .unwrap();
    let changing = agents.caffeine.changes.lock().await;
    let request = tokio::spawn({
        let agents = agents.clone();
        async move {
            agents
                .caffeinate(KeepAwake::Always, CaffeineEnd::NextWake)
                .await
        }
    });
    tokio::task::yield_now().await;
    // The wake reads the caffeine that stands, then waits behind the
    // request that replaces it.
    let wake = tokio::spawn({
        let agents = agents.clone();
        async move { agents.caffeine_woke().await }
    });
    tokio::task::yield_now().await;
    assert_eq!(agents.caffeine(), Some(before));
    drop(changing);
    let after = request.await.unwrap().unwrap();
    wake.await.unwrap();
    assert_eq!(agents.caffeine(), Some(after));
}
