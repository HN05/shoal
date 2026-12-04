use super::*;
use crate::test_daemon::Connect as _;
use shoal_core::execution::recovery;
use shoal_daemon::test_daemon::TestDaemon;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::executions::TrackedAgent;

/// This test's process, which holds the claims it takes.
fn this() -> shoal_protocol::processes::Identity {
    shoal_core::process::identity::capture(std::process::id())
        .unwrap()
        .expect("the test's own process")
}

/// A process that ran and ended.
fn ended() -> shoal_protocol::processes::Identity {
    let mut child = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    let identity = shoal_core::process::identity::capture(child.id())
        .unwrap()
        .expect("the running child");
    child.kill().unwrap();
    child.wait().unwrap();
    identity
}

/// The cause memory pressure saves.
fn memory() -> shoal_protocol::agent_ends::EndCause {
    shoal_protocol::agent_ends::EndCause::Pressure {
        load: shoal_protocol::agent_ends::Load::Memory,
    }
}

/// A restore that ran without a tracked wrapper has the daemon forget the
/// agent it claimed and restored; one no restore claimed stays.
#[tokio::test]
async fn a_restore_without_a_wrapper_leaves_its_agent_out() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("restored").await;
    let space = SpaceSelector::id(&workspace.id);
    let agent = TrackedAgent::named("claude");
    let execution = ExecutionId::from("stopped");
    let record = recovery::RecordExt::new(&agent, None, recovery::Stage::Stopped, None);
    let agents = &daemon.manager.agents;
    (agents.seed_saved_record(&workspace.id, &execution, record, None))
        .await
        .unwrap();
    let connector = daemon.connector();
    let unclaimed = restored(space.clone(), vec![execution.clone()])
        .send(&connector)
        .await;
    assert!(unclaimed.is_err(), "{unclaimed:?}");

    claim(&connector, space.clone(), execution.clone(), this())
        .await
        .unwrap();
    restored(space.clone(), vec![execution])
        .send(&connector)
        .await
        .unwrap();

    let saved = read(&connector, space).await.unwrap();
    assert!(saved.agents.is_empty(), "{saved:?}");
}

/// A saved agent a restore claimed refuses another claim until the restore
/// releases it, and its claim takes the stopped commands along.
#[tokio::test]
async fn a_claimed_agent_refuses_another_claim_until_released() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("claimed").await;
    let space = SpaceSelector::id(&workspace.id);
    let agent = TrackedAgent::named("claude");
    let execution = ExecutionId::from("stopped");
    let record = recovery::Record {
        cause: Some(memory()),
        ..recovery::RecordExt::new(&agent, None, recovery::Stage::Stopped, None)
    };
    let agents = &daemon.manager.agents;
    (agents.seed_saved_record(&workspace.id, &execution, record, None))
        .await
        .unwrap();
    let command = ExecutionId::from("command");
    (agents.seed_stopped_command(&workspace.id, &command, &["make"]))
        .await
        .unwrap();
    let connector = daemon.connector();

    let claimed = claim(&connector, space.clone(), execution.clone(), this())
        .await
        .unwrap();
    assert_eq!(claimed.agent.execution, execution);
    let cause = claimed.agent.stop.and_then(|stop| stop.cause);
    assert_eq!(cause, Some(memory()));
    let commands: Vec<_> = claimed.commands.iter().map(|taken| &taken.id).collect();
    assert_eq!(commands, [&command]);
    let refused = claim(&connector, space.clone(), execution.clone(), this()).await;
    assert!(refused.is_err(), "{refused:?}");

    release(space.clone(), vec![execution.clone(), command])
        .send(&connector)
        .await
        .unwrap();
    claim(&connector, space, execution, this()).await.unwrap();
}

/// A resume without an agent takes the stopped commands once: the daemon
/// forgets them as it hands them over.
#[tokio::test]
async fn stopped_commands_are_taken_once() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("commands").await;
    let space = SpaceSelector::id(&workspace.id);
    let command = ExecutionId::from("command");
    (daemon
        .manager
        .agents
        .seed_stopped_command(&workspace.id, &command, &["make"]))
    .await
    .unwrap();
    let connector = daemon.connector();

    let taken = take_commands(&connector, space.clone()).await.unwrap();
    let argv: Vec<_> = taken.iter().map(|taken| taken.argv.clone()).collect();
    assert_eq!(argv, [vec!["make".to_owned()]]);
    assert!(take_commands(&connector, space).await.unwrap().is_empty());
}

/// A claim whose claimant's process ended gives way to the next restore's,
/// as the file lock it replaces ended with its process.
#[tokio::test]
async fn a_claim_ends_with_the_process_that_took_it() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("abandoned").await;
    let space = SpaceSelector::id(&workspace.id);
    let agent = TrackedAgent::named("claude");
    let execution = ExecutionId::from("stopped");
    let record = recovery::RecordExt::new(&agent, None, recovery::Stage::Stopped, None);
    (daemon.manager.agents)
        .seed_saved_record(&workspace.id, &execution, record, None)
        .await
        .unwrap();
    let connector = daemon.connector();
    claim(&connector, space.clone(), execution.clone(), ended())
        .await
        .unwrap();

    claim(&connector, space, execution, this()).await.unwrap();
}
