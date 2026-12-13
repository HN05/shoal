use crate::daemon::Manager;
use crate::daemon::scope::Access;
use crate::daemon::scope::Caller;
use crate::model::Workspace;
use shoal_protocol::launches::Launch;
use shoal_protocol::launches::LaunchSource;
use shoal_protocol::launches::SpaceChoice;
use shoal_protocol::protocol::LaunchAnswer;
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    daemon::test_support::{global_config, manager, repository},
    refusal::Reason,
};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::launches::StartTarget;

/// A workspace whose agent stopped and awaits `shoal resume`, on a machine
/// that starts agents without limits, with its agent's execution.
async fn stopped_workspace(
    manager: &Manager,
    temp: &tempfile::TempDir,
) -> (Workspace, ExecutionId) {
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [agents.profiles.claude]\ncommand = ['sh']\n",
    ));
    let path = repository(temp.path(), "repo");
    let path = path.to_str().unwrap().into();
    let repo = manager
        .repositories
        .register(path, None, None)
        .await
        .unwrap();
    let workspace = manager.create_workspace(&repo.id, "work".into(), None, None, None);
    let workspace = workspace.await.unwrap();
    let execution = ExecutionId::from("stopped-agent".to_owned());
    (manager.agents.seed_stopping(
        manager,
        &workspace.id,
        &execution,
        &shoal_protocol::executions::TrackedAgent::named("claude"),
    ))
    .await
    .unwrap();
    (workspace, execution)
}

/// Whether the agent of `execution` stays saved.
async fn kept(manager: &Manager, execution: &ExecutionId) -> bool {
    manager.agents.saved_record(execution).await.is_some()
}

/// A start of the agent of `workspace` on a task in the worker mode, as
/// `shoal start --in` sends it once the mode is named, replacing its
/// stopped agent when `replace`.
fn start_in(workspace: &Workspace, replace: bool) -> Launch {
    Launch {
        in_workspace: Some(SpaceChoice::Space(SpaceSelector::id(&workspace.id))),
        mode: Some(crate::config::modes::ModeName::DEFAULT),
        agent: Some("claude".into()),
        task: vec!["Fix the login".into()],
        replace,
        ..Launch::default()
    }
}

#[tokio::test]
async fn a_start_without_replace_is_refused_by_a_stopped_agent() {
    let (temp, manager) = manager().await;
    let (workspace, stopped) = stopped_workspace(&manager, &temp).await;
    let launch = start_in(&workspace, false);

    let checked = manager
        .spaces
        .check_launch(&*manager, launch.clone(), Caller::root())
        .await;
    let launched = manager
        .spaces
        .launch(
            &manager.daemon(),
            launch,
            LaunchSource::Manual,
            Caller::root(),
        )
        .await
        .and_then(LaunchAnswer::launched);

    for refused in [checked.map(drop), launched.map(drop)] {
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| Reason::of(error) == Some(Reason::StoppedAgent)),
            "{refused:?}"
        );
    }
    assert!(kept(&manager, &stopped).await);
}

#[tokio::test]
async fn a_replacing_start_discards_the_stopped_agent_and_queues_its_own() {
    let (temp, manager) = manager().await;
    let (workspace, stopped) = stopped_workspace(&manager, &temp).await;
    let launch = start_in(&workspace, true);

    let checked = manager
        .spaces
        .check_launch(&*manager, launch.clone(), Caller::root())
        .await
        .unwrap();
    assert!(
        kept(&manager, &stopped).await,
        "the check discarded the stopped agent"
    );
    let launched = manager
        .spaces
        .launch(
            &manager.daemon(),
            launch,
            LaunchSource::Manual,
            Caller::root(),
        )
        .await
        .and_then(LaunchAnswer::launched);

    assert_eq!(checked.map(|checked| checked.id), Some(workspace.id));
    assert!(launched.unwrap().entry.is_some());
    assert!(!kept(&manager, &stopped).await);
}

#[tokio::test]
async fn a_replacing_start_that_is_refused_keeps_the_stopped_agent() {
    let (temp, manager) = manager().await;
    let (workspace, stopped) = stopped_workspace(&manager, &temp).await;
    let launch = Launch {
        agent: Some("missing".into()),
        ..start_in(&workspace, true)
    };

    let refused = manager
        .spaces
        .launch(
            &manager.daemon(),
            launch,
            LaunchSource::Manual,
            Caller::root(),
        )
        .await
        .and_then(LaunchAnswer::launched);

    assert!(refused.is_err(), "an unknown agent started");
    assert!(kept(&manager, &stopped).await);
}

/// A creation on an existing workspace's branch starts no agent, so the
/// workspace's stopped agent refuses a start's check but not its own.
#[tokio::test]
async fn a_creation_check_passes_a_workspace_with_a_stopped_agent() {
    let (temp, manager) = manager().await;
    let (workspace, _stopped) = stopped_workspace(&manager, &temp).await;
    let branch = workspace.branch().map(ToString::to_string);
    let launch = Launch {
        target: Some(StartTarget::Repository(
            workspace.repository_id().to_string(),
        )),
        branch,
        mode: Some(crate::config::modes::ModeName::DEFAULT),
        ..Launch::default()
    };

    let created = manager
        .spaces
        .check_creation_launch(&*manager, launch.clone(), Caller::root())
        .await;
    let started = manager
        .spaces
        .check_launch(&*manager, launch, Caller::root())
        .await;

    let created = created.unwrap().map(|workspace| workspace.id);
    assert_eq!(created, Some(workspace.id));
    assert!(
        started
            .as_ref()
            .is_err_and(|error| Reason::of(error) == Some(Reason::StoppedAgent)),
        "{started:?}"
    );
}

#[tokio::test]
async fn a_start_of_a_workspace_s_own_agent_reads_what_it_names_before_queuing() {
    let (temp, manager) = manager().await;
    let (workspace, _stopped) = stopped_workspace(&manager, &temp).await;
    let other =
        manager.create_workspace(workspace.repository_id(), "other".into(), None, None, None);
    let other = other.await.unwrap();
    let launch = Launch {
        reads: vec![SpaceSelector::id(&other.id)],
        ..start_in(&workspace, true)
    };

    let launched = manager
        .spaces
        .launch(
            &manager.daemon(),
            launch,
            LaunchSource::Manual,
            Caller::root(),
        )
        .await
        .and_then(LaunchAnswer::launched)
        .unwrap();

    assert!(launched.entry.is_some());
    let reads: Vec<_> = (launched.space.accesses.iter())
        .filter(|access| access.access == crate::model::Access::Read)
        .map(|read| &read.worktree.id)
        .collect();
    assert_eq!(reads, [&other.repository.worktree.id]);
    let recorded = manager.spaces.space_by_id(&workspace.id).await.unwrap();
    assert_eq!(recorded.accesses, launched.space.accesses);
}

#[tokio::test]
async fn a_chat_with_in_is_refused_and_replaces_nothing() {
    let (temp, manager) = manager().await;
    let (workspace, stopped) = stopped_workspace(&manager, &temp).await;
    let launch = Launch {
        mode: Some("chat".into()),
        ..start_in(&workspace, true)
    };

    let refused = manager
        .spaces
        .launch(
            &manager.daemon(),
            launch,
            LaunchSource::Manual,
            Caller::root(),
        )
        .await
        .and_then(LaunchAnswer::launched);

    let refused = format!("{:#}", refused.expect_err("a chat replaced the agent"));
    assert!(refused.contains("--read"), "{refused}");
    assert!(kept(&manager, &stopped).await);
}

#[tokio::test]
async fn a_scoped_caller_replaces_no_stopped_agent_of_its_own_space() {
    let (temp, manager) = manager().await;
    let (workspace, stopped) = stopped_workspace(&manager, &temp).await;
    let caller = Caller {
        space_id: workspace.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };

    let launched = start_in(&workspace, true);
    let daemon = manager.daemon();
    let refused = manager
        .spaces
        .launch(&daemon, launched, LaunchSource::Manual, &caller);

    assert!(refused.await.is_err());
    assert!(kept(&manager, &stopped).await);
}
