use super::*;
use shoal_core::test_support::stalls::{HANG_LIMIT, guard, guard_within};
use shoal_protocol::{
    events::SpaceEvent,
    log::{LogEntry, LogFilter},
    runs::{CommandKey, RunEnd},
};

use crate::execution::CommandRun;

/// The command the rerun test runs: its first run counts itself and waits
/// to be stopped, its next counts itself and ends.
const COUNTED_RUNS: &str = "n=$(cat runs 2>/dev/null || echo 0); echo $((n + 1)) > runs; \
     trap 'exit 0' TERM; if [ \"$n\" = 0 ]; then while :; do sleep 1; done; fi";

#[tokio::test]
#[ignore = "admitted command launched by the rerun test"]
async fn admitted_command_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let wrapper = super::super::Wrapper::here(None);
    let id = SpaceSelector::Id(std::env::var("SHOAL_TEST_WORKSPACE").unwrap().into());
    // `--now` starts the first run at once, but not the one after a stop.
    let run = CommandRun {
        directory: Some(std::env::var_os("SHOAL_TEST_RUN_DIRECTORY").unwrap().into()),
        key: CommandKey::Named("build".into()),
        configured: None,
        now: true,
    };
    let command = vec!["sh".into(), "-c".into(), COUNTED_RUNS.into()];
    let code = crate::execution::run_command(wrapper.caller(), id, command, Some(run))
        .await
        .unwrap();
    std::process::exit(code);
}

fn counted_command(
    manager: &Manager,
    workspace: &crate::model::Workspace,
) -> tokio::process::Command {
    let directory = workspace.path.join("api");
    fs::create_dir(&directory).unwrap();
    let test = "execution::tests::overload::admitted_commands::admitted_command_child";
    let mut command = child_command(manager, workspace, test);
    command.env("SHOAL_TEST_RUN_DIRECTORY", directory);
    command
}

fn runs(workspace: &crate::model::Workspace) -> u32 {
    let counted = fs::read_to_string(workspace.path.join("api/runs")).unwrap_or_default();
    counted.trim().parse().unwrap_or(0)
}

#[tokio::test]
async fn a_command_protection_stops_runs_again_once_readings_recover() {
    let (_root, manager, workspace, serving) = fixture().await;
    let command = run_child(counted_command(&manager, &workspace));
    let queue = manager.agents.agent_queue();
    let running = guard("the measured run", async {
        loop {
            if let [running] = queue.running_measured().as_slice()
                && runs(&workspace) == 1
            {
                break running.id.clone();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(queue.stop_measured(
        &running,
        shoal_protocol::runs::CommandStop::Protection {
            reading: shoal_protocol::test_support::pressure::IN_USE,
        },
        "critical memory pressure"
    ));
    // The stopped run waits for healthy readings before it runs again.
    guard("the waiting one-shot", async {
        while queue.waiting_oneshots().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert_eq!(runs(&workspace), 1);
    publish_recovery(&manager);
    assert_eq!(
        guard_within(2 * HANG_LIMIT, "the command's exit", command)
            .await
            .unwrap()
            .unwrap(),
        0
    );
    assert_eq!(runs(&workspace), 2);
    // The space's log keeps both runs, the stopped one cut short.
    assert_eq!(
        command_runs(&manager, &workspace).await,
        [RunEnd::Stopped, RunEnd::Finished]
    );
    serving.abort();
}

#[tokio::test]
#[ignore = "command launched inside an admitted one by the nesting test"]
async fn nested_command_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    // It runs inside the admitted command of the nesting test.
    let admitted = crate::env::Environment::from_iter([(crate::env::ADMITTED_RUN, "1")]);
    let wrapper = super::super::Wrapper::here(None).inheriting(admitted);
    let id = SpaceSelector::Id(std::env::var("SHOAL_TEST_WORKSPACE").unwrap().into());
    let run = CommandRun {
        directory: None,
        key: CommandKey::Named("nested".into()),
        configured: None,
        now: false,
    };
    let command = vec!["true".into()];
    let code = crate::execution::run_command(wrapper.caller(), id, command, Some(run))
        .await
        .unwrap();
    std::process::exit(code);
}

async fn command_runs(manager: &Manager, workspace: &crate::model::Workspace) -> Vec<RunEnd> {
    let user = crate::client::connection::Connector {
        paths: manager.paths.clone(),
        scope: None,
    };
    let space = Some(SpaceSelector::id(&workspace.id));
    let log = crate::client::log::log(&user, space, LogFilter::Entries, 100);
    (log.await.unwrap().into_iter())
        .filter_map(|entry| match entry {
            LogEntry::Event(event) => match event.details.event {
                SpaceEvent::CommandRan { command } => Some(command.end),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_command_inside_an_admitted_one_runs_without_its_own_admission() {
    let (_root, manager, workspace, serving) = fixture().await;
    let test = "execution::tests::overload::admitted_commands::nested_command_child";
    let mut command = child_command(&manager, &workspace, test);
    command.env(crate::env::ADMITTED_RUN, "1");
    assert_eq!(
        guard_within(2 * HANG_LIMIT, "the command's exit", run_child(command))
            .await
            .unwrap()
            .unwrap(),
        0
    );
    assert!(command_runs(&manager, &workspace).await.is_empty());
    serving.abort();
}

#[tokio::test]
async fn a_signal_ends_a_stopped_command_that_waits_to_run_again() {
    let (_root, manager, workspace, serving) = fixture().await;
    let mut child = counted_command(&manager, &workspace).spawn().unwrap();
    let queue = manager.agents.agent_queue();
    let running = guard("the measured run", async {
        loop {
            if let [running] = queue.running_measured().as_slice()
                && runs(&workspace) == 1
            {
                break running.id.clone();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    let registered_runs = || {
        shoal_store::executions::of_space(&manager.store.state(), &workspace.id)
            .into_iter()
            .filter(|execution| execution.details.shoal_run)
            .count()
    };
    assert_eq!(registered_runs(), 1);
    assert!(queue.stop_measured(
        &running,
        shoal_protocol::runs::CommandStop::Protection {
            reading: shoal_protocol::test_support::pressure::IN_USE,
        },
        "critical memory pressure"
    ));
    guard("the waiting one-shot", async {
        while queue.waiting_oneshots().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert_eq!(registered_runs(), 0);
    // The PID is the child's, not yet reaped.
    let pid = rustix::process::Pid::from_raw(child.id().unwrap().cast_signed()).unwrap();
    rustix::process::kill_process(pid, rustix::process::Signal::TERM).unwrap();
    let status = guard("the child's exit", child.wait()).await.unwrap();
    assert!(!status.success(), "{status:?}");
    assert_eq!(runs(&workspace), 1);
    serving.abort();
}
