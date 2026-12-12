use shoal_core::test_support::git;
use shoal_daemon::test_daemon::{TestDaemon, configure};
use shoal_http::test_support::Server;

use super::*;

#[tokio::test]
async fn missing_required_label_leaves_the_remote_branch_absent() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("topic").await;
    let server = Server::start(|_| (200, Vec::new(), b"[]".to_vec()));
    let host = &server.host;
    configure(&daemon.manager, &format!("[machine.forges.'{host}']\ntype = 'github'\nagent_token = 'agent'\n[pr]\nrequired_labels = ['area/']\n")).await;
    let remote = tempfile::tempdir().unwrap();
    git(remote.path(), &["init", "--bare"]);
    let path = &workspace.path;
    git(path, &["config", "protocol.file.allow", "always"]);
    git(
        path,
        &[
            "remote",
            "set-url",
            "origin",
            &format!("http://{host}/team/repo"),
        ],
    );
    git(
        path,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            remote.path().to_str().unwrap(),
        ],
    );
    let caller = Caller::of(&daemon.manager.paths);
    let reporter = Reporter {
        paths: caller.paths,
        id: "open",
        cancelled: tokio::sync::watch::channel(false).1,
    };
    let selector = SpaceSelector::id(&workspace.id);
    let result = push_and_open(caller, selector, PullOptions::default(), &reporter).await;
    let error = format!("{:#}", result.unwrap_err());
    assert!(
        error.contains("needs a label starting with area/"),
        "{error}"
    );
    let heads = || {
        git(
            remote.path(),
            &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
        )
    };
    assert_eq!(heads(), "");
    git(path, &["push", "origin", "topic"]);
    assert_eq!(heads().trim(), "topic");
}
