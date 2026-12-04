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

    let named = vec![command];
    let taken = (take_commands(&connector, space.clone(), named.clone()))
        .await
        .unwrap();
    let argv: Vec<_> = taken.iter().map(|taken| taken.argv.clone()).collect();
    assert_eq!(argv, [vec!["make".to_owned()]]);
    let again = take_commands(&connector, space, named).await.unwrap();
    assert!(again.is_empty(), "{again:?}");
}

/// A resume of one execution takes only its stopped command; the other's
/// stays for a later resume.
#[tokio::test]
async fn a_resume_of_one_execution_takes_only_its_stopped_command() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("commands").await;
    let space = SpaceSelector::id(&workspace.id);
    let (picked, other) = (ExecutionId::from("picked"), ExecutionId::from("other"));
    for (execution, argv) in [(&picked, "make"), (&other, "test")] {
        (daemon.manager.agents)
            .seed_stopped_command(&workspace.id, execution, &[argv])
            .await
            .unwrap();
    }
    let connector = daemon.connector();

    let taken = (take_commands(&connector, space.clone(), vec![picked]))
        .await
        .unwrap();

    let argv: Vec<_> = taken.iter().map(|taken| taken.argv.clone()).collect();
    assert_eq!(argv, [vec!["make".to_owned()]]);
    let left = read(&connector, space).await.unwrap();
    let left: Vec<_> = left.commands.iter().map(|command| &command.id).collect();
    assert_eq!(left, [&other]);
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

/// Stopped commands a resume claimed and left, as its process ended
/// before its agent started, go to the next resume that takes them.
#[tokio::test]
async fn a_dead_resumes_commands_go_to_the_next_resume() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("abandoned").await;
    let space = SpaceSelector::id(&workspace.id);
    let (agent, command) = (ExecutionId::from("stopped"), ExecutionId::from("command"));
    let record = recovery::RecordExt::new(
        &TrackedAgent::named("claude"),
        None,
        recovery::Stage::Stopped,
        None,
    );
    let agents = &daemon.manager.agents;
    (agents.seed_saved_record(&workspace.id, &agent, record, None))
        .await
        .unwrap();
    (agents.seed_stopped_command(&workspace.id, &command, &["make"]))
        .await
        .unwrap();
    let connector = daemon.connector();
    claim(&connector, space.clone(), agent, ended())
        .await
        .unwrap();

    let taken = take_commands(&connector, space, vec![command])
        .await
        .unwrap();

    let argv: Vec<_> = taken.iter().map(|taken| taken.argv.clone()).collect();
    assert_eq!(argv, [vec!["make".to_owned()]]);
}

/// A stopped agent a resume claimed and left, as its process ended before
/// its agent started, still becomes a last session as a stop keeps it.
#[tokio::test]
async fn a_dead_resumes_agent_is_kept_as_a_last_session() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("abandoned").await;
    let space = SpaceSelector::id(&workspace.id);
    let execution = ExecutionId::from("stopped");
    let record = recovery::RecordExt::new(
        &TrackedAgent::named("claude"),
        None,
        recovery::Stage::Stopped,
        None,
    );
    let manager = &daemon.manager;
    (manager
        .agents
        .seed_saved_record(&workspace.id, &execution, record, None))
    .await
    .unwrap();
    let connector = daemon.connector();
    claim(&connector, space.clone(), execution.clone(), ended())
        .await
        .unwrap();

    (manager.agents)
        .keep_stopped_as_last_sessions(&**manager, &space)
        .await
        .unwrap();

    let saved = read(&connector, space).await.unwrap();
    let kept: Vec<_> = saved.sessions.iter().map(|session| &session.id).collect();
    assert_eq!(kept, [&execution]);
}
