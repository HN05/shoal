use crate::daemon::scope::Caller;
use crate::daemon::test_support::{global_config, manager, repository};
use crate::test_support::git;
use shoal_protocol::launches::{Launch, LaunchSource, StartTarget};
use shoal_protocol::protocol::LaunchAnswer;

/// A registered repository, its HEAD, and a mode whose workspaces are at a
/// commit.
async fn machine(
    manager: &crate::daemon::Manager,
    temp: &tempfile::TempDir,
) -> (crate::model::Repository, String) {
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [modes.inspect]\nbranch = false\nweight = 'light'\n\
         [agents.profiles.claude]\ncommand = ['sh']\n",
    ));
    let checkout = repository(temp.path(), "repo");
    let head = git(&checkout, &["rev-parse", "HEAD"]).trim().to_owned();
    let repo = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    (repo, head)
}

fn inspect(repo: &crate::model::Repository) -> Launch {
    Launch {
        target: Some(StartTarget::Repository(repo.id.to_string())),
        mode: Some("inspect".into()),
        agent: Some("claude".into()),
        task: vec!["focus: testing".into()],
        ..Launch::default()
    }
}

/// A start in a mode whose workspaces have no branch, naming no branch,
/// records a workspace at the default branch's head that skips setup,
/// rather than beginning as a chat.
#[tokio::test]
async fn a_start_in_a_mode_without_a_branch_opens_a_workspace_at_the_default_head() {
    let (temp, manager) = manager().await;
    let (repo, head) = machine(&manager, &temp).await;
    let launch = inspect(&repo);

    let launched = (manager.spaces.launch(
        &manager.daemon(),
        launch,
        LaunchSource::Manual,
        Caller::root(),
    ))
    .await
    .and_then(LaunchAnswer::launched)
    .unwrap();

    let workspace = manager
        .spaces
        .workspace_by_id(&launched.space.id)
        .await
        .unwrap();
    assert_eq!(workspace.branch(), None);
    assert_eq!(
        workspace.at().map(|at| at.commit.as_str()),
        Some(head.as_str())
    );
    assert!(workspace.setup_skipped);
    assert!(launched.entry.is_some());
}

#[tokio::test]
async fn a_start_at_a_commit_keeps_its_name_and_disposable() {
    let (temp, manager) = manager().await;
    let (repo, _) = machine(&manager, &temp).await;
    let launch = Launch {
        name: Some("Read only".parse().unwrap()),
        disposable: true,
        ..inspect(&repo)
    };

    let launched = (manager.spaces.launch(
        &manager.daemon(),
        launch,
        LaunchSource::Manual,
        Caller::root(),
    ))
    .await
    .and_then(LaunchAnswer::launched)
    .unwrap();

    let workspace = (manager.spaces.workspace_by_id(&launched.space.id))
        .await
        .unwrap();
    assert_eq!(workspace.name, "Read only");
    assert!(workspace.disposable);
}

/// A base that names no commit refuses the start before it records a
/// space, since the start resolves its commit first.
#[tokio::test]
async fn a_start_at_a_commit_refuses_a_base_that_names_none() {
    let (temp, manager) = manager().await;
    let (repo, _) = machine(&manager, &temp).await;
    let launch = Launch {
        base: Some("no-such-ref".into()),
        ..inspect(&repo)
    };

    let refused = (manager.spaces.launch(
        &manager.daemon(),
        launch,
        LaunchSource::Manual,
        Caller::root(),
    ))
    .await
    .and_then(LaunchAnswer::launched)
    .unwrap_err();

    let refused = format!("{refused:#}");
    assert!(refused.contains("no-such-ref"), "{refused}");
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());
}
