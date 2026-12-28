use crate::daemon::test_support::{manager, repository};
use crate::{config::repo::ConflictPolicy, daemon::scope::Caller, model::PortRequest};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::resources::{Definition, LockMode, ResourceLease, Scope};
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn converting_a_read_workspace_into_a_chat_keeps_its_reader_reading_nothing() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    let reader = manager
        .start_reader(
            &SpaceSelector::id(&workspace.id),
            "review".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let converted = crate::daemon::conversions::pending::ConvertedChat {
        agent: "claude".into(),
        execution: shoal_ids::execution_ids::ExecutionId::generate(),
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };
    (manager.spaces.convert_worktree_to_chat(
        &*manager,
        &workspace.id,
        &converted,
        shoal_daemon_base::stops::HandoverHold::Free,
    ))
    .await
    .unwrap();

    let reader = manager.spaces.space_by_id(&reader.id).await.unwrap();
    let reads =
        (reader.accesses.iter()).filter(|access| access.access == crate::model::Access::Read);
    assert_eq!(reads.count(), 0, "{:?}", reader.accesses);
}

#[tokio::test]
async fn converting_a_workspace_into_a_chat_releases_its_ports_and_permits() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    let request = PortRequest {
        port: None,
        env_var: None,
        reason: None,
        on_conflict: Some(ConflictPolicy::Auto),
    };
    let selector = SpaceSelector::id(&workspace.id);
    (manager.leases)
        .acquire_port(&*manager, &selector, "web".into(), request, Caller::root())
        .await
        .unwrap();
    let permit = permit(&workspace.id);
    let definition = Definition {
        capacity: 1,
        reason: None,
        resources: Default::default(),
    };
    (manager.store)
        .write(move |tx| shoal_leases::resources::record_granted(tx, &permit, &definition))
        .await
        .unwrap();
    let converted = crate::daemon::conversions::pending::ConvertedChat {
        agent: "claude".into(),
        execution: shoal_ids::execution_ids::ExecutionId::generate(),
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };
    (manager.spaces.convert_worktree_to_chat(
        &*manager,
        &workspace.id,
        &converted,
        shoal_daemon_base::stops::HandoverHold::Free,
    ))
    .await
    .unwrap();

    let ports = manager.leases.reserved_ports(Some(&workspace.id));
    assert_eq!(ports.len(), 0, "{ports:?}");
    let id = workspace.id.clone();
    let permits = (manager.store)
        .read(move |db| Ok(shoal_leases::resources::leases(db.state(), Some(&id))))
        .await
        .unwrap();
    assert_eq!(permits.len(), 0, "{permits:?}");
}

/// The user's permit of a global pool in the space `id`.
fn permit(id: &SpaceId) -> ResourceLease {
    ResourceLease {
        repository: None,
        mode: LockMode::Permit,
        id: "permit".into(),
        workspace_id: id.clone(),
        scope: Scope::Global,
        pool: "pool".into(),
        name: "default".into(),
        resource: "pool".into(),
        reason: None,
        created_at: shoal_protocol::time::UnixTime::from_seconds(0),
        acquirer: shoal_protocol::acquirers::Acquirer::User,
    }
}
