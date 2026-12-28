use std::cell::Cell;

use super::*;
use crate::{
    paths::Paths,
    protocol::{self, Body, ErrorCode, Response},
};
use tokio::{io::BufReader, net::UnixListener};

pub(in crate::execution) async fn answer(listener: &UnixListener, body: Body) -> serde_json::Value {
    let (mut stream, _) = listener.accept().await.unwrap();
    let request: serde_json::Value = protocol::read(&mut BufReader::new(&mut stream))
        .await
        .unwrap();
    let response = Response::new(request["id"].as_u64().unwrap(), body);
    protocol::write(&mut stream, &response).await.unwrap();
    request["method"].clone()
}

#[tokio::test(start_paused = true)]
async fn failed_waits_and_prompts_log_once_and_retry_until_the_agent_is_prompted() {
    let root = tempfile::tempdir().unwrap();
    let paths = CommandPaths::new(Paths::for_test(root.path()), None);
    std::fs::create_dir_all(paths.socket.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(&paths.socket).unwrap();
    let space = SpaceId::from("chat");
    let sent = Cell::new(0);
    let prompting = prompt_when_due(&paths, &space, None, || async {
        sent.set(sent.get() + 1);
        anyhow::ensure!(sent.get() > 2, "terminal unavailable");
        Ok(Prompt::Sent)
    });

    let daemon = async {
        let waiting = serde_json::json!({"await_agent_wake": {"workspace": "chat", "due": true}});
        let failed = Body::error(ErrorCode::OperationFailed, "busy");
        assert_eq!(answer(&listener, failed).await, waiting);
        let report = answer(&listener, Body::Ok).await;
        let error = &report["report_wake_end"]["ended"]["failed"]["error"];
        assert!(error.as_str().unwrap().contains("busy"), "{report}");
        assert_eq!(answer(&listener, Body::Ok).await, waiting);
        let report = answer(&listener, Body::Ok).await;
        let failure = &report["report_wake_end"];
        assert_eq!(failure["space"], "chat");
        let error = failure["ended"]["failed"]["error"].as_str().unwrap();
        assert!(error.contains("terminal unavailable"), "{error}");
        assert_eq!(answer(&listener, Body::Ok).await, waiting);
        assert_eq!(answer(&listener, Body::Ok).await, waiting);
        let prompted = answer(&listener, Body::Ok).await;
        assert_eq!(prompted["await_agent_wake"]["due"], false);
        assert_eq!(sent.get(), 3);
    };
    tokio::select! {
        () = prompting => panic!("the wrapper stopped waiting"),
        () = daemon => (),
        () = tokio::time::sleep(Duration::from_secs(600)) => panic!("no prompt"),
    }
}

async fn close_unanswered(listener: &UnixListener) -> serde_json::Value {
    let (mut stream, _) = listener.accept().await.unwrap();
    let request: serde_json::Value = protocol::read(&mut BufReader::new(&mut stream))
        .await
        .unwrap();
    request["method"].clone()
}

#[tokio::test(start_paused = true)]
async fn a_wait_cut_off_by_a_restart_reports_only_a_failure_of_the_new_daemon() {
    let root = tempfile::tempdir().unwrap();
    let paths = CommandPaths::new(Paths::for_test(root.path()), None);
    std::fs::create_dir_all(paths.socket.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(&paths.socket).unwrap();
    let space = SpaceId::from("chat");
    let prompting = prompt_when_due(&paths, &space, None, || async { Ok(Prompt::Sent) });

    let daemon = async {
        let waiting =
            |due| serde_json::json!({"await_agent_wake": {"workspace": "chat", "due": due}});
        assert_eq!(close_unanswered(&listener).await, waiting(true));
        drop(listener);
        std::fs::remove_file(&paths.socket).unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;
        let listener = UnixListener::bind(&paths.socket).unwrap();
        // A starting daemon closes the waits that reach it.
        assert_eq!(close_unanswered(&listener).await, waiting(true));
        let unknown = Body::error(ErrorCode::ScopeDenied, "not reattached");
        assert_eq!(answer(&listener, unknown).await, waiting(true));
        assert_eq!(answer(&listener, Body::Ok).await, waiting(true));

        assert_eq!(close_unanswered(&listener).await, waiting(false));
        let failed = || Body::error(ErrorCode::OperationFailed, "busy");
        assert_eq!(answer(&listener, failed()).await, waiting(false));
        let report = answer(&listener, Body::Ok).await;
        let error = &report["report_wake_end"]["ended"]["failed"]["error"];
        assert!(error.as_str().unwrap().contains("busy"), "{report}");
        assert_eq!(answer(&listener, failed()).await, waiting(false));
        assert_eq!(answer(&listener, Body::Ok).await, waiting(false));
    };
    tokio::select! {
        () = prompting => panic!("the wrapper stopped waiting"),
        () = daemon => (),
        () = tokio::time::sleep(Duration::from_secs(600)) => panic!("the wait did not go on"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_skipped_prompt_rearms_without_waiting_for_delivery() {
    let root = tempfile::tempdir().unwrap();
    let paths = CommandPaths::new(Paths::for_test(root.path()), None);
    std::fs::create_dir_all(paths.socket.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(&paths.socket).unwrap();
    let space = SpaceId::from("chat");
    let claimed = Cell::new(true);
    let prompting = prompt_when_due(&paths, &space, None, || async {
        Ok(if claimed.replace(false) {
            Prompt::Skipped
        } else {
            Prompt::Sent
        })
    });
    let daemon = async {
        for due in [true, true, false] {
            let request = answer(&listener, Body::Ok).await;
            assert_eq!(request["await_agent_wake"]["due"], due, "{request}");
        }
    };
    tokio::select! {
        () = prompting => panic!("the wrapper stopped waiting"),
        () = daemon => (),
        () = tokio::time::sleep(Duration::from_secs(600)) => panic!("no prompt"),
    }
}

#[test]
fn an_empty_prompt_the_wrapper_cannot_prompt_awaits_the_user() {
    let detached = |acp: Option<super::super::acp::Opening>| super::super::Mode::Detached {
        log: "agent.log".into(),
        job: false,
        jobserver: None,
        restores: Vec::new(),
        acp: acp.map(Box::new),
    };
    let acp = super::super::acp::Opening {
        sessions: "sessions".into(),
        directories: Vec::new(),
        mcp_servers: Vec::new(),
        instructions: String::new(),
        prompt: None,
        origin: crate::launch::SessionOrigin::New,
        model: Default::default(),
    };
    let reported = |opened, mode: super::super::Mode| reported_opening(opened, None, &mode);
    assert_eq!(
        reported(NewSession::Unprompted, detached(None)),
        NewSession::AwaitsUser
    );
    assert_eq!(
        reported(NewSession::Unprompted, detached(Some(acp))),
        NewSession::Unprompted
    );
    assert_eq!(
        reported(NewSession::Prompted, detached(None)),
        NewSession::Prompted
    );
}

#[tokio::test(start_paused = true)]
async fn a_failure_that_goes_on_is_reported_again() {
    let root = tempfile::tempdir().unwrap();
    let paths = CommandPaths::new(Paths::for_test(root.path()), None);
    std::fs::create_dir_all(paths.socket.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(&paths.socket).unwrap();
    let space = SpaceId::from("chat");
    let prompting = prompt_when_due(&paths, &space, None, || async {
        Err(anyhow::anyhow!("terminal unavailable"))
    });
    let started = Instant::now();
    let daemon = async {
        let mut reports = Vec::new();
        while reports.len() < 3 {
            let request = answer(&listener, Body::Ok).await;
            if request["report_wake_end"].is_object() {
                reports.push(started.elapsed());
            }
        }
        for pair in reports.windows(2) {
            let apart = pair[1] - pair[0];
            assert!(apart >= REPORT_INTERVAL, "{reports:?}");
            assert!(apart < REPORT_INTERVAL + RETRY_INTERVAL * 3, "{reports:?}");
        }
    };
    tokio::select! {
        () = prompting => panic!("the wrapper stopped waiting"),
        () = daemon => (),
        () = tokio::time::sleep(Duration::from_secs(3600)) => panic!("no report"),
    }
}

/// The daemon keeps the failure a wrapper reports, and tells of it once the
/// agent's updates outlast it.
#[tokio::test]
async fn a_reported_failure_alerts_while_the_updates_wait() {
    use shoal_daemon::test_daemon::{Caller, FailedWakes, TestDaemon};
    use shoal_protocol::state::{AgentState, ExecutionState};
    use shoal_store::test_support::seeds;

    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("reviewer").await;
    let manager = daemon.manager.clone();
    let id = workspace.id.clone();
    (manager.store)
        .write(move |tx| seeds::bare_execution(tx, "agent", &id, ExecutionState::Running))
        .await
        .unwrap();
    let paths = CommandPaths::new(manager.paths.clone(), None);
    let space = SpaceSelector::id(&workspace.id);
    (manager.agents)
        .set_agent_state(
            &*manager,
            &space,
            AgentState::Idle,
            Some("agent".into()),
            None,
        )
        .await
        .unwrap();
    let message = "Review the new head".into();
    (manager.coordination)
        .send_space_message(&*manager, Caller::root(), &space, message, Vec::new())
        .await
        .unwrap();
    let failure = anyhow::anyhow!("terminal unavailable");
    for _ in 0..2 {
        assert!(report_failure(&paths, &workspace.id, &failure).await);
    }
    let id = workspace.id.clone();
    let logged = (manager.store)
        .read(move |db| shoal_store::test_support::journal::kinds(db, &id))
        .await
        .unwrap();
    let failures = logged.iter().filter(|kind| *kind == "wake_failed");
    assert_eq!(failures.count(), 1);

    let mut waiting = FailedWakes::default();
    let start = shoal_protocol::time::UnixTime::now();
    for at in [start, start + Duration::from_secs(3600)] {
        (manager.agents)
            .tell_failed_wakes(&*manager, &mut waiting, at)
            .await;
    }
    let alerts = manager.notifications.list(false, 10).await.unwrap();
    assert!(
        (alerts.iter()).any(|alert| alert.message.contains("terminal unavailable")),
        "{alerts:?}"
    );
}
