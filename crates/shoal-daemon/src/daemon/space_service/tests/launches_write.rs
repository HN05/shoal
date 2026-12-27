use std::sync::Arc;

use crate::daemon::Manager;
use crate::daemon::scope::Caller;
use crate::daemon::test_support::{global_config, manager, repository};
use crate::model::{Access, Workspace};
use shoal_protocol::launches::{Launch, LaunchSource};
use shoal_protocol::model::WorktreeSelector;
use shoal_protocol::protocol::{LaunchAnswer, Launched};

/// A workspace on a machine that starts agents without limits.
async fn workspace(manager: &Manager, temp: &tempfile::TempDir) -> Workspace {
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [agents.profiles.claude]\ncommand = ['sh']\n",
    ));
    let path = repository(temp.path(), "repo");
    let path = path.to_str().unwrap().into();
    let repo = manager.repositories.register(path, None, None).await;
    let repo = repo.unwrap().id;
    let created = manager.create_workspace(&repo, "work".into(), None, None, None);
    created.await.unwrap()
}

async fn write(manager: &Arc<Manager>, workspace: &Workspace) -> anyhow::Result<Launched> {
    let launch = Launch {
        write: Some(WorktreeSelector::Number(
            workspace.repository.worktree.number,
        )),
        agent: Some("claude".into()),
        task: vec!["Finish the fix".into()],
        ..Launch::default()
    };
    let daemon = manager.daemon();
    let launched = (manager.spaces).launch(&daemon, launch, LaunchSource::Manual, Caller::root());
    launched.await.and_then(LaunchAnswer::launched)
}

#[tokio::test]
async fn a_new_space_works_in_the_worktree_it_starts_to_write() {
    let (temp, manager) = manager().await;
    let workspace = workspace(&manager, &temp).await;
    let left = workspace.id.clone();
    (manager.store)
        .write(move |tx| {
            shoal_spaces::spaces::records::work_in(tx, &left, None);
            Ok(())
        })
        .await
        .unwrap();

    let launched = write(&manager, &workspace).await.unwrap();

    let started = manager.spaces.space_by_id(&launched.space.id).await;
    let started = started.unwrap().into_workspace().unwrap();
    let worktree = &workspace.repository.worktree.id;
    assert_eq!(started.repository.worktree.id, *worktree);
    let state = manager.store.state();
    let accessors = shoal_spaces::accesses::records::accessors(&state, worktree);
    let access = accessors.iter().find(|access| access.space == started.id);
    let access = access.expect("the new space has access");
    assert!(access.hold && access.access == Access::Write);
}

#[tokio::test]
async fn a_start_to_write_a_worktree_another_space_works_in_records_nothing() {
    let (temp, manager) = manager().await;
    let workspace = workspace(&manager, &temp).await;

    let refused = write(&manager, &workspace).await.unwrap_err();

    assert!(format!("{refused:#}").contains("--read"), "{refused:#}");
    assert_eq!(manager.spaces.list_workspaces().await.unwrap().len(), 1);
}
