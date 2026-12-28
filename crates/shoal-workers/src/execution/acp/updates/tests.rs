use tokio::net::UnixListener;

use super::*;
use crate::{
    execution::wake::tests::answer,
    paths::Paths,
    protocol::{Body, ErrorCode},
};

#[tokio::test(start_paused = true)]
async fn refused_updates_are_reported_and_retried() {
    let root = tempfile::tempdir().unwrap();
    let paths = CommandPaths::new(Paths::for_test(root.path()), None);
    std::fs::create_dir_all(paths.socket.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(&paths.socket).unwrap();
    let space = ExecutionSpace {
        id: "chat".into(),
        number: 1.into(),
        worktree: None,
        path: root.path().into(),
    };
    let source = FromDaemon::new(paths.clone(), &space);
    let daemon = async {
        let refused = || Body::error(ErrorCode::OperationFailed, "refused");
        answer(&listener, refused()).await;
        let report = answer(&listener, Body::Ok).await;
        let error = &report["report_wake_end"]["ended"]["failed"]["error"];
        assert!(error.as_str().unwrap().contains("refused"), "{report}");
        for _ in 0..2 {
            let request = answer(&listener, refused()).await;
            assert!(request["report_wake_end"].is_null(), "{request}");
        }
    };
    tokio::select! {
        _ = source.read_updates() => panic!("the wrapper read refused updates"),
        () = daemon => (),
        () = tokio::time::sleep(std::time::Duration::from_secs(600)) => panic!("no retry"),
    }
}
