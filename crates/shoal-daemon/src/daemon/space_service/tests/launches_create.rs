use crate::daemon::Manager;
use crate::daemon::links::issue::test_support::Fixture;
use crate::daemon::scope::Caller;
use crate::daemon::test_support::{global_config, manager, repository};
use shoal_protocol::launches::{ItemChoice, Launch, StartTarget};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;

/// A registered repository and an agent that starts without limits, which
/// `agent.default` names.
async fn machine(manager: &Manager, temp: &tempfile::TempDir) -> crate::model::Repository {
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [agent]\ndefault = 'claude'\n[agents.claude]\ncommand = ['sh']\n",
    ));
    let path = repository(temp.path(), "repo");
    let path = path.to_str().unwrap().into();
    manager
        .repositories
        .register(path, None, None)
        .await
        .unwrap()
}

/// A creation in `repo` on `branch`.
fn on_branch(repo: &crate::model::Repository, branch: &str) -> Launch {
    Launch {
        target: Some(StartTarget::Repository(repo.id.to_string())),
        branch: Some(branch.into()),
        ..Launch::default()
    }
}

/// A creation records a workspace on the branch it names, at the top
/// without a parent, and queues no agent there, though `agent.default`
/// names one.
#[tokio::test]
async fn a_creation_records_a_top_level_workspace_without_an_agent() {
    let (temp, manager) = manager().await;
    let repo = machine(&manager, &temp).await;

    let started = (manager.spaces.create_placed_workspace(
        &manager.daemon(),
        on_branch(&repo, "fix"),
        (None, None),
        Caller::root(),
    ))
    .await
    .unwrap();

    assert_eq!(started.workspace.branch().map(|b| b.as_str()), Some("fix"));
    assert_eq!(
        started.workspace.parent.unwrap().id,
        shoal_ids::space_ids::SpaceId::root()
    );
    assert!(started.entry.is_none());
    assert!(
        manager
            .agents
            .queue_entries(&*manager,)
            .await
            .unwrap()
            .is_empty()
    );
}

/// A creation on the issue that the space it goes below links, which would
/// reopen that space below itself, is refused with the issue and the
/// workspace that links it.
#[tokio::test]
async fn a_creation_on_the_issue_its_parent_links_names_both() {
    let issue = Fixture::new(&["fix"], &[], "").await;
    let parent = &issue.workspaces[0];
    issue.link(parent).await;
    let launch = Launch {
        issue: Some(ItemChoice::Named("7".parse().unwrap())),
        ..Launch::default()
    };
    let below = Some(SpaceSelector::id(&parent.id));

    let refused = (issue.manager.spaces.create_placed_workspace(
        &issue.manager.daemon(),
        launch,
        (below, None),
        Caller::root(),
    ))
    .await;

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("/team/repo/issues/7"), "{error}");
    assert!(
        error.contains(&format!("workspace {}", Selector::from(parent.number))),
        "{error}"
    );
    assert_eq!(
        issue.manager.spaces.list_workspaces().await.unwrap().len(),
        1
    );
}

/// The new branch the refusal names creates a child on the issue.
#[tokio::test]
async fn a_creation_on_its_parent_s_issue_with_a_branch_creates_a_child() {
    let issue = Fixture::new(&["fix"], &[], "").await;
    let parent = &issue.workspaces[0];
    issue.link(parent).await;
    let launch = Launch {
        issue: Some(ItemChoice::Named("7".parse().unwrap())),
        branch: Some("other".into()),
        ..Launch::default()
    };
    let below = Some(SpaceSelector::id(&parent.id));

    let started = (issue.manager.spaces.create_placed_workspace(
        &issue.manager.daemon(),
        launch,
        (below, None),
        Caller::root(),
    ))
    .await
    .unwrap();

    let child = &started.workspace;
    assert_eq!(child.branch().map(|b| b.as_str()), Some("other"));
    assert_eq!(child.parent.as_ref().map(|p| &p.id), Some(&parent.id));
}

/// A scoped caller's creation with a bare `--copy` made outside any
/// workspace copies the caller's own workspace, as settling it did.
#[tokio::test]
async fn a_scoped_creations_bare_copy_takes_the_callers_own_workspace() {
    let (temp, manager) = manager().await;
    let repo = machine(&manager, &temp).await;
    let own = manager.create_workspace(&repo.id, "own".into(), Some("main".into()), None, None);
    let own = own.await.unwrap();
    let launch = Launch {
        copy: Some(shoal_protocol::launches::SpaceChoice::Current),
        directory: Some(temp.path().to_owned()),
        ..on_branch(&repo, "copied")
    };
    let caller = crate::daemon::test_support::caller_in(&SpaceSelector::id(&own.id));
    let started = (manager.spaces)
        .create_placed_workspace(&manager.daemon(), launch, (None, None), &caller)
        .await
        .unwrap();
    assert_eq!(
        started.workspace.branch().map(|b| b.as_str()),
        Some("copied")
    );
}
