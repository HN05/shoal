use super::*;
use crate::stand_in::fixture::Fixture;
use shoal_core::test_support::git;
use shoal_forge::test_support::Server;
use shoal_protocol::config::permissions::{PermissionsConfig, Pushes};

async fn setup(server: &Server) -> (Fixture, Workspace) {
    let host = &server.host;
    let mut fixture = Fixture::new(&format!(
        "[machine.forges.'{host}']\ntype = 'github'\nagent_token = 'agent'\n"
    ))
    .await;
    fixture.origin(&format!("http://{host}/team/repo"));
    let workspace = fixture.workspace("workspace", "topic").await;
    let remote = fixture.root.path().join("remote");
    git(
        &fixture.checkout,
        &["init", "--bare", remote.to_str().unwrap()],
    );
    git(
        &workspace.path,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            remote.to_str().unwrap(),
        ],
    );
    (fixture, workspace)
}

async fn check(fixture: &Fixture, workspace: &Workspace) -> Result<bool> {
    fixture
        .links
        .check_open_pull(
            &fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            &[],
            Caller::root(),
        )
        .await
}

fn permissions(push: Pushes, pr_open: Opening) -> PermissionsConfig {
    PermissionsConfig {
        push: Some(push),
        pr_open: Some(pr_open),
        ..PermissionsConfig::ROOT
    }
}

#[tokio::test]
async fn direct_and_held_pushes_skip_lookup_until_the_final_decision() {
    let server = Server::start(|_| (200, vec![], b"[]".to_vec()));
    let (mut fixture, workspace) = setup(&server).await;
    for (push, opening, held, propose) in [
        (Pushes::Direct, Opening::Direct, false, false),
        (Pushes::Direct, Opening::Propose, false, true),
        (Pushes::Propose, Opening::Direct, true, true),
    ] {
        fixture.daemon.permissions = Some(permissions(push, opening));
        let before = server.received().len();
        assert_eq!(check(&fixture, &workspace).await.unwrap(), held);
        assert_eq!(server.received().len(), before);
        let daemon = &fixture.daemon;
        let checks = fixture
            .links
            .pull_checks(daemon, &workspace, Caller::root())
            .await
            .unwrap();
        let plan = checks
            .plan(daemon, &workspace, &[], held, Caller::root())
            .await
            .unwrap();
        assert_eq!(plan, PullPlan::New { propose });
    }
    fixture.daemon.permissions = Some(permissions(Pushes::Propose, Opening::Deny));
    let error = check(&fixture, &workspace).await.unwrap_err().to_string();
    assert!(error.contains("cannot open PRs"), "{error}");
}

#[tokio::test]
async fn final_request_rechecks_review_after_an_early_pass() {
    let server = Server::start(|_| (200, vec![], b"[]".to_vec()));
    let (mut fixture, workspace) = setup(&server).await;
    let held = check(&fixture, &workspace).await.unwrap();
    fixture.daemon.review_required = true;
    let selector = SpaceSelector::id(&workspace.id);
    let result = fixture
        .links
        .open_pull(
            &fixture.daemon,
            &selector,
            PullOptions::default(),
            held,
            Caller::root(),
        )
        .await;
    let error = result.unwrap_err().to_string();
    assert!(error.contains("review required"), "{error}");
    fixture.daemon.review_required = false;
    fixture.daemon.repository_files.insert(
        workspace.repository_id().clone(),
        "[pr]\nrequired_labels = ['area/']".into(),
    );
    let error = check(&fixture, &workspace).await.unwrap_err().to_string();
    assert!(
        error.contains("needs a label starting with area/"),
        "{error}"
    );
}

#[tokio::test]
async fn existing_fork_pr_exempts_only_new_pr_rules() {
    let server = Server::start(|_| {
        (
            200,
            vec![],
            br#"[{"number":7,"head":{"ref":"mapped","repo":{"full_name":"fork/repo"}}}]"#.to_vec(),
        )
    });
    let (mut fixture, workspace) = setup(&server).await;
    let path = &workspace.path;
    git(
        path,
        &[
            "remote",
            "add",
            "fork",
            &format!("http://{}/fork/repo", server.host),
        ],
    );
    git(path, &["config", "remote.pushDefault", "fork"]);
    git(
        path,
        &[
            "config",
            "remote.fork.push",
            "refs/heads/topic:refs/heads/mapped",
        ],
    );
    git(
        path,
        &[
            "remote",
            "set-url",
            "--push",
            "fork",
            fixture.root.path().join("remote").to_str().unwrap(),
        ],
    );
    fixture.daemon.permissions = Some(permissions(Pushes::Propose, Opening::Deny));
    assert!(check(&fixture, &workspace).await.unwrap());
    let daemon = &fixture.daemon;
    let checks = fixture
        .links
        .pull_checks(daemon, &workspace, Caller::root())
        .await
        .unwrap();
    assert_eq!(
        checks
            .plan(daemon, &workspace, &[], true, Caller::root())
            .await
            .unwrap(),
        PullPlan::Link(7)
    );
    fixture.daemon.permissions = Some(permissions(Pushes::Deny, Opening::Deny));
    let error = check(&fixture, &workspace).await.unwrap_err().to_string();
    assert!(error.contains("cannot push"), "{error}");
    git(path, &["push", "fork", "topic:mapped"]);
    assert!(!check(&fixture, &workspace).await.unwrap());
}

#[tokio::test]
async fn lookup_failure_stops_the_push_when_review_would_refuse() {
    let server = Server::start(|_| (403, vec![], b"forbidden".to_vec()));
    let (mut fixture, workspace) = setup(&server).await;
    fixture.daemon.review_required = true;
    let error = check(&fixture, &workspace).await.unwrap_err();
    assert!(format!("{error:#}").contains("403"), "{error:#}");
}

#[tokio::test]
async fn invalid_workspace_stops_the_push_before_any_forge_request() {
    let server = Server::start(|_| (200, vec![], b"[]".to_vec()));
    let (mut fixture, workspace) = setup(&server).await;
    fixture.daemon.moved.insert(workspace.id.clone());
    let error = check(&fixture, &workspace).await.unwrap_err().to_string();
    assert!(error.contains("worktree moved"), "{error}");
    fixture.daemon.moved.clear();
    fixture.daemon.workspaces[0].state = shoal_protocol::state::WorkspaceState::Removing;
    let error = check(&fixture, &workspace).await.unwrap_err().to_string();
    assert!(error.contains("cannot accept a PR"), "{error}");
    assert_eq!(server.received().len(), 0);
}
