use std::time::Duration;

use shoal_core::test_support::stalls::guard;

use super::*;
use crate::{
    paths::Paths,
    protocol::VERSION,
    test_daemon::{daemon_refusing, daemon_speaking},
};

type Methods = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

async fn received(methods: &Methods, expected: &[&str]) {
    guard("the reports", async {
        while methods.lock().unwrap().len() < expected.len() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert_eq!(*methods.lock().unwrap(), expected);
}

/// As the daemon restarts.
#[tokio::test]
async fn a_turn_that_ends_while_no_daemon_answers_is_reported_to_the_next() {
    let root = tempfile::tempdir().unwrap();
    let paths = CommandPaths::new(Paths::for_test(root.path()), None);
    std::fs::create_dir_all(paths.socket.parent().unwrap()).unwrap();
    let stopping = tokio::net::UnixListener::bind(&paths.socket).unwrap();
    let reports = Reports::start(paths.clone(), "w".into());
    reports.send(Report::TurnEnded(None));
    reports.send(Report::TurnFailed);
    drop(guard("the first report", stopping.accept()).await.unwrap());
    drop(stopping);
    std::fs::remove_file(&paths.socket).unwrap();

    let (_daemon, methods) = daemon_speaking(&paths, VERSION);
    received(&methods, &["set_agent_state", "report_turn_failure"]).await;
}

#[tokio::test]
async fn a_report_the_daemon_refuses_gives_way_to_the_next() {
    let root = tempfile::tempdir().unwrap();
    let paths = CommandPaths::new(Paths::for_test(root.path()), None);
    let (_daemon, methods) = daemon_refusing(&paths, VERSION, &[0]);
    let reports = Reports::start(paths, "w".into());
    reports.send(Report::State(AgentState::Working));
    reports.send(Report::TurnEnded(None));
    received(&methods, &["refused set_agent_state", "set_agent_state"]).await;
}
