use std::cell::Cell;

use super::*;
use crate::{
    paths::Paths,
    protocol::{self, Body, ErrorCode, Response},
};
use tokio::{io::BufReader, net::UnixListener};

async fn answer(listener: &UnixListener, body: Body) -> serde_json::Value {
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
