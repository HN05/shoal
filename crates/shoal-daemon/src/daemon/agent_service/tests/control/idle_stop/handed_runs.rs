use super::*;
use shoal_agents::handed_runs::RunnerExit;
use shoal_core::test_support::stalls::guard;
use shoal_ids::run_ids::RunId;
use shoal_protocol::handed_runs::{RunOutput, RunResult};
use shoal_store::test_support::refusals::{self, Refusal};

/// A run its runner holds, the files of its output, and the runner's exit.
type Handed = (RunId, RunOutput, RunnerExit);

/// What a runner of a command that succeeded reports.
const PASSED: RunResult = RunResult {
    code: 0,
    seconds: 1,
};

/// Offer a run of `true` in `target` to a fake runner, which runs until
/// stopped, as a process of the agent `execution` runs in `workspace` asks.
async fn offer_run(
    manager: &Manager,
    (workspace, execution): (&Workspace, &StartedExecution),
    target: &Workspace,
) -> Option<Handed> {
    let handed = shoal_protocol::handed_runs::HandedRun {
        command: vec!["true".into()],
        key: shoal_protocol::runs::CommandKey::Argv(vec!["true".into()]),
        configured: None,
        now: false,
        directory: None,
        working_directory: target.path.clone(),
        env: Default::default(),
    };
    let agent_process = Caller {
        execution: Some(crate::daemon::scope::ScopedExecution {
            id: execution.plan.id.clone(),
            kind: ExecutionKind::Command,
            agent_execution: None,
        }),
        ..Caller::of_space(workspace.id.clone())
    };
    let selector = SpaceSelector::id(&target.id);
    let handed = manager
        .agents
        .hand_run(manager, &agent_process, (&selector, handed))
        .await
        .unwrap();
    handed.map(|(started, exit)| (started.run, started.output, exit))
}

/// Hand a run of `true` in `workspace` to a fake runner, as a process of
/// the agent `execution` runs asks.
async fn handed_run(
    manager: &Manager,
    workspace: &Workspace,
    execution: &StartedExecution,
) -> Handed {
    (offer_run(manager, (workspace, execution), workspace).await)
        .expect("an agent's run goes to a runner")
}

/// Once a stop ends a fake runner.
async fn stopped(exit: RunnerExit) {
    guard("the runner's stop", exit).await;
}

/// End `run` in `workspace` as its runner reports.
async fn end_handed_run(manager: &Manager, workspace: &Workspace, run: RunId) {
    report_end(manager, workspace, run).await.unwrap();
}

/// Report the end of `run` in `workspace` as its runner does.
async fn report_end(manager: &Manager, workspace: &Workspace, run: RunId) -> anyhow::Result<()> {
    let runner = Caller::of_space(workspace.id.clone());
    (manager.agents)
        .end_run(manager, &runner, run, PASSED)
        .await
}

/// The messages that report a command's end, once one arrives.
async fn first_command_ends(manager: &Manager, workspace: &Workspace) -> Vec<String> {
    let ended = async {
        loop {
            let ends = command_ends(manager, workspace).await;
            if !ends.is_empty() {
                return ends;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    guard("the run's end", ended).await
}

/// The unread messages of `workspace`'s agent that report a command's end.
async fn command_ends(manager: &Manager, workspace: &Workspace) -> Vec<String> {
    let selector = SpaceSelector::id(&workspace.id);
    let messages = manager.agents.agent_messages(manager, &selector).await;
    (messages.unwrap().into_iter())
        .filter(|message| message.kind == AlertKind::CommandEnded)
        .map(|message| message.message)
        .collect()
}

/// Whether the restore of `workspace`'s agent starts.
async fn restore_starts(manager: &Manager, workspace: &Workspace) -> bool {
    manager.agents.dispatch_queue(manager).await.unwrap();
    let entries = manager.agents.queue_entries(manager).await.unwrap();
    entries.iter().any(|entry| {
        entry.space() == Some(&workspace.id) && entry.state == crate::state::QueueState::Starting
    })
}

#[tokio::test]
async fn an_agent_asleep_while_its_command_waits_is_restored_by_the_command_s_end() {
    let (root, manager) = manager().await;
    let repo = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    manager.publish_config(crate::daemon::test_support::global_config(
        "[machine.overload.disk]\nenabled = false",
    ));
    let (workspace, execution) = agent(&manager, &repo.id, "waits", IDLE).await;
    let (run, _output, _runner) = handed_run(&manager, &workspace, &execution).await;
    let (leave, left) = tokio::sync::oneshot::channel::<()>();
    let follower = {
        let (manager, run) = (manager.clone(), run.clone());
        tokio::spawn(async move {
            let left = async {
                let _ = left.await;
            };
            manager.agents.follow_run(&run, left).await.unwrap()
        })
    };

    manager
        .agents
        .stop_idle_agents(&*manager, later())
        .await
        .unwrap();
    assert!(
        *execution.stop.borrow(),
        "an agent its command keeps waiting sleeps"
    );
    // The agent's stop ends the client it ran, which cancels nothing.
    drop(leave);
    assert_eq!(follower.await.unwrap(), None);
    manager
        .agents
        .queue_agent_restore(&*manager, &execution.plan.id)
        .await
        .unwrap();
    // Its wrapper went without restoring it, and its execution ended.
    let ended = execution.plan.id.clone();
    (manager.store)
        .write(move |db| {
            shoal_store::test_support::seeds::ended_execution(db, &ended)?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(!restore_starts(&manager, &workspace).await);

    end_handed_run(&manager, &workspace, run).await;

    let ends = command_ends(&manager, &workspace).await;
    assert!(
        ends.iter().any(|end| end.contains("exit code 0")),
        "{ends:?}"
    );
    assert!(restore_starts(&manager, &workspace).await);
}

#[tokio::test]
async fn a_result_its_client_received_after_the_turn_reaches_the_agent_put_to_sleep() {
    let (root, manager) = manager().await;
    let repo = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let (workspace, execution) = agent(&manager, &repo.id, "received", IDLE).await;
    let (run, _output, _runner) = handed_run(&manager, &workspace, &execution).await;
    let follower = {
        let (manager, run) = (manager.clone(), run.clone());
        tokio::spawn(async move {
            (manager.agents)
                .follow_run(&run, std::future::pending())
                .await
                .unwrap()
        })
    };
    // The client follows before the run ends, so the result goes to it.
    while !manager.agents.handed_run_followed(&run) {
        tokio::task::yield_now().await;
    }
    end_handed_run(&manager, &workspace, run).await;
    assert!(follower.await.unwrap().is_some());
    assert!(command_ends(&manager, &workspace).await.is_empty());

    manager
        .agents
        .stop_idle_agents(&*manager, later())
        .await
        .unwrap();

    assert!(*execution.stop.borrow());
    let ends = command_ends(&manager, &workspace).await;
    assert_eq!(ends.len(), 1, "{ends:?}");
}

#[tokio::test]
async fn a_leaving_client_stops_its_run_whose_runner_s_exit_ends_it_without_a_result() {
    let (root, manager) = manager().await;
    let repo = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let (workspace, execution) = agent(&manager, &repo.id, "leaves", IDLE).await;
    let (run, _output, exit) = handed_run(&manager, &workspace, &execution).await;

    let followed = (manager.agents)
        .follow_run(&run, std::future::ready(()))
        .await
        .unwrap();
    assert_eq!(followed, None);
    stopped(exit).await;
    (manager.agents)
        .runner_exited(&*manager, run.clone())
        .await
        .unwrap();

    let ends = command_ends(&manager, &workspace).await;
    assert!(
        ends.iter()
            .any(|end| end.contains("ended without a result")),
        "{ends:?}"
    );
    let end = (manager.agents)
        .follow_run(&run, std::future::pending())
        .await
        .unwrap();
    assert!(
        matches!(end, Some(shoal_protocol::handed_runs::RunEnd::Lost { .. })),
        "{end:?}"
    );
}

#[tokio::test]
async fn done_stops_the_runners_of_its_space() {
    let (root, manager) = manager().await;
    let repo = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let (workspace, execution) = agent(&manager, &repo.id, "done", IDLE).await;
    let (_run, _output, exit) = handed_run(&manager, &workspace, &execution).await;

    manager.agents.end_handed_runs(&workspace.id);

    stopped(exit).await;
}

#[tokio::test]
async fn an_agent_s_run_in_another_space_stays_attached() {
    let (root, manager) = manager().await;
    let repo = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let (workspace, execution) = agent(&manager, &repo.id, "caller", IDLE).await;
    let other = manager
        .create_workspace(&repo.id, "other".into(), None, None, None)
        .await
        .unwrap();

    let offered = offer_run(&manager, (&workspace, &execution), &other).await;

    assert!(offered.is_none());
}

#[tokio::test]
async fn a_starting_daemon_ends_a_run_whose_runner_is_gone_without_a_result() {
    let (root, manager) = manager().await;
    let repo = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let (workspace, execution) = agent(&manager, &repo.id, "earlier", IDLE).await;
    // The fake runner dies with the daemon that waited on it.
    let (_run, _output, exit) = handed_run(&manager, &workspace, &execution).await;
    drop(exit);

    manager.watch_earlier_runners();

    let ends = first_command_ends(&manager, &workspace).await;
    assert!(ends[0].contains("ended without a result"), "{ends:?}");
}

#[tokio::test]
async fn a_starting_daemon_ends_a_run_with_the_result_its_runner_wrote() {
    let (root, manager) = manager().await;
    let repo = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let (workspace, execution) = agent(&manager, &repo.id, "earlier", IDLE).await;
    // The command passed while the daemon was away, and its runner gave up
    // reporting it.
    let (_run, output, exit) = handed_run(&manager, &workspace, &execution).await;
    shoal_core::run_results::write(&output.result(), PASSED).unwrap();
    drop(exit);

    manager.watch_earlier_runners();

    let ends = first_command_ends(&manager, &workspace).await;
    assert!(ends[0].contains("ended with exit code 0 "), "{ends:?}");
}

#[tokio::test]
async fn a_run_whose_end_the_store_refused_ends_once_the_store_takes_it() {
    let (root, manager) = manager().await;
    let repo = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let (workspace, execution) = agent(&manager, &repo.id, "full", IDLE).await;
    let (run, output, exit) = handed_run(&manager, &workspace, &execution).await;
    let full = Refusal::of(&["handed_runs"], "disk full");
    full.impose_in(&manager.store).await.unwrap();

    // The runner writes its result, the store refuses its report, and it
    // exits.
    shoal_core::run_results::write(&output.result(), PASSED).unwrap();
    let reported = report_end(&manager, &workspace, run.clone()).await;
    assert!(reported.is_err());
    let exited = (manager.agents).runner_exited(&*manager, run.clone()).await;
    assert!(exited.is_err());
    drop(exit);
    manager.watch_runner(run, std::future::ready(()));
    refusals::lift_in(&manager.store).await.unwrap();

    let ends = first_command_ends(&manager, &workspace).await;
    assert!(ends[0].contains("ended with exit code 0 "), "{ends:?}");
}
