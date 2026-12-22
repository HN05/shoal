use shoal_protocol::protocol::ItemMethod;

use super::*;
use crate::daemon::scope::{Access, Caller};
use crate::daemon::test_support::{manager, repository};

#[tokio::test]
async fn an_agent_reads_its_own_repository_s_sections_from_its_space() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let registered = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None);
    let registered = registered.await.unwrap();
    let workspace = manager.create_workspace(&registered.id, "agent".into(), None, None, None);
    let workspace = workspace.await.unwrap();
    let caller = Caller {
        space_id: workspace.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let reads = ForgeReads::repository(&manager, &caller, registered.id.clone());
    let target = reads.target(&registered.id).await.unwrap();
    let labels = confined(&manager, &caller, ItemMethod::Labels { target }).await;
    assert!(labels.is_ok(), "{labels:?}");
}

#[tokio::test]
async fn an_agent_reads_another_repository_s_sections_by_its_remote() {
    let (root, manager) = manager().await;
    let own = repository(root.path(), "own");
    let own = manager
        .repositories
        .register(own.to_str().unwrap().into(), None, None);
    let own = own.await.unwrap();
    let other = repository(root.path(), "other");
    let origin = "https://forge.example/team/other.git";
    crate::daemon::test_support::git(&other, &["remote", "add", "origin", origin]);
    let other = manager
        .repositories
        .register(other.to_str().unwrap().into(), None, None);
    let other = other.await.unwrap();
    let workspace = manager.create_workspace(&own.id, "agent".into(), None, None, None);
    let workspace = workspace.await.unwrap();
    let caller = Caller {
        space_id: workspace.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let reads = ForgeReads::repository(&manager, &caller, other.id.clone());
    let target = reads.target(&other.id).await;
    let target = target.unwrap();
    assert!(
        matches!(target.context, Some(ItemContext::Space { .. })),
        "{target:?}"
    );
    assert!(target.repository.is_some(), "{target:?}");
    let labels = confined(&manager, &caller, ItemMethod::Labels { target }).await;
    assert!(labels.is_ok(), "{labels:?}");
}
