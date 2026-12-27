use super::*;
use crate::conversions::pending::Pending;
use crate::model::{Access, Workspace, WorktreeSelector};
use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_daemon_base::callers::ScopedExecution;
use shoal_protocol::executions::ExecutionKind;

#[test]
fn only_the_space_s_running_agent_moves_the_space() {
    let agent = ExecutionId::from("agent".to_owned());
    let command = ExecutionId::from("command".to_owned());
    let running = || Some(agent.clone());
    assert_eq!(asking_agent(Some(&agent), running()), Some(agent.clone()));
    assert_eq!(asking_agent(Some(&command), running()), None);
    assert_eq!(asking_agent(None, running()), None);
    assert_eq!(asking_agent(Some(&agent), None), None);
}

async fn workspaces(manager: &Fixture) -> (Workspace, Workspace) {
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create =
        |name: &'static str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    (create("fix").await.unwrap(), create("docs").await.unwrap())
}

fn run_by(space: &shoal_ids::space_ids::SpaceId, agent: ExecutionId) -> Caller {
    Caller {
        execution: Some(ScopedExecution {
            id: agent,
            kind: ExecutionKind::Command,
            agent_execution: None,
        }),
        ..Caller::of_space(space.clone())
    }
}

#[tokio::test]
async fn the_agent_of_a_space_moves_it_where_a_shell_enters_the_worktree() {
    let manager = Fixture::new().await;
    let (fix, docs) = workspaces(&manager).await;
    let worktree = fix.repository.worktree.id.clone();
    (manager.spaces)
        .set_worktree_access(&*manager, &docs.id, &worktree, Access::Read, None)
        .await
        .unwrap();
    let left = fix.id.clone();
    (manager.store)
        .write(move |tx| {
            crate::spaces::records::work_in(tx, &left, None);
            Ok(())
        })
        .await
        .unwrap();
    let agent = manager.run_agent(&docs.id).await;
    let to = || DirectoryTarget::Worktree(WorktreeSelector::Id(worktree.clone()));

    let entered = (manager.spaces)
        .change_directory_for(&manager.daemon(), Caller::root(), to())
        .await
        .unwrap();
    assert_eq!(
        entered,
        DirectoryChange::Enters {
            path: fix.path.clone()
        }
    );

    let caller = run_by(&docs.id, agent);
    let moves = (manager.spaces)
        .change_directory_for(&manager.daemon(), &caller, to())
        .await
        .unwrap();
    assert!(
        matches!(&moves, DirectoryChange::Moves { worktree: Some(moved), .. } if moved.id == worktree),
        "{moves:?}"
    );
    let recorded = crate::conversions::pending::conversion(&manager.store.state(), &docs.id);
    match recorded.unwrap().map(|conversion| conversion.pending) {
        Some(Pending::Directory(to)) => assert_eq!(to.worktree, Some(worktree)),
        other => panic!("expected the recorded move: {other:?}"),
    }
}

#[tokio::test]
async fn an_agent_moves_its_space_only_into_its_own_repository_s_checkout() {
    let manager = Fixture::new().await;
    let (_, docs) = workspaces(&manager).await;
    let other = repository(manager.root.path(), "other");
    let other = manager
        .register_repository(other.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let agent = manager.run_agent(&docs.id).await;
    let caller = run_by(&docs.id, agent);
    let to = DirectoryTarget::Checkout(Some(Selector::from(&other.id)));
    let refused = (manager.spaces)
        .change_directory_for(&manager.daemon(), &caller, to)
        .await
        .unwrap_err();
    let refusal = format!("{refused:#}");
    assert!(
        refusal.contains("its own repository's checkout"),
        "{refusal}"
    );
}

#[tokio::test]
async fn an_agent_moves_its_space_only_into_a_worktree_no_other_space_works_in() {
    let manager = Fixture::new().await;
    let (fix, docs) = workspaces(&manager).await;
    let worktree = fix.repository.worktree.id.clone();
    (manager.spaces)
        .set_worktree_access(&*manager, &docs.id, &worktree, Access::Read, None)
        .await
        .unwrap();
    let agent = manager.run_agent(&docs.id).await;
    let caller = run_by(&docs.id, agent);
    let to = DirectoryTarget::Worktree(WorktreeSelector::Id(worktree));
    let refused = (manager.spaces)
        .change_directory_for(&manager.daemon(), &caller, to)
        .await
        .unwrap_err();
    let refusal = format!("{refused:#}");
    assert!(refusal.contains("fix works in"), "{refusal}");
}

#[tokio::test]
async fn an_agent_moves_its_space_back_to_where_it_worked_before() {
    let manager = Fixture::new().await;
    let (_, docs) = workspaces(&manager).await;
    let agent = manager.run_agent(&docs.id).await;
    let caller = run_by(&docs.id, agent);
    let refused = (manager.spaces)
        .change_directory_for(&manager.daemon(), &caller, DirectoryTarget::Previous)
        .await
        .unwrap_err();
    let refusal = format!("{refused:#}");
    assert!(refusal.contains("nowhere to go back to"), "{refusal}");

    let left = docs.id.clone();
    (manager.store)
        .write(move |tx| {
            crate::spaces::records::change_directory(tx, &left, None);
            Ok(())
        })
        .await
        .unwrap();
    let moves = (manager.spaces)
        .change_directory_for(&manager.daemon(), &caller, DirectoryTarget::Previous)
        .await
        .unwrap();

    let worktree = &docs.repository.worktree.id;
    assert!(
        matches!(&moves, DirectoryChange::Moves { worktree: Some(moved), .. } if moved.id == *worktree),
        "{moves:?}"
    );
}
