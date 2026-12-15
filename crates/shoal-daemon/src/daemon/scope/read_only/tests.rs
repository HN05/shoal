use crate::daemon::{
    scope::{Access, Caller, authorize},
    test_support::{manager, repository, workspace_below},
};
use crate::protocol::{AgentMethod, MergingMethod, Operation, RepositoryMethod, SpaceMethod};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

fn caller(space: &SpaceId, access: Access) -> Caller {
    Caller {
        space_id: space.clone(),
        execution: None,
        granted: None,
        access,
        vouched: None,
        device: None,
    }
}

/// A read-only scope reads the spaces below its own, and is refused what
/// the same scope may otherwise do there: a read that changes the agent's
/// watch, and a change.
#[tokio::test]
async fn read_only_scope_reads_without_changing() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repository = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repository.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = workspace_below(&manager, &repository, "child", &parent.id, None).await;
    let operations = |space: &SpaceId| {
        let space = SpaceSelector::id(space);
        [
            Operation::Space(SpaceMethod::SpaceStatus {
                space: space.clone(),
            }),
            // Listing a space's alerts leaves them unread.
            Operation::Alert(crate::protocol::AlertMethod::ListAlerts {
                recorded_on: None,
                to: crate::protocol::AlertsFor::Space {
                    space: space.clone(),
                },
                unread_only: true,
                limit: 50,
            }),
            Operation::Agent(AgentMethod::AgentUpdates {
                space: space.clone(),
            }),
            Operation::Alert(crate::protocol::AlertMethod::MarkAlertsRead {
                alerts: Vec::new(),
                elsewhere: Default::default(),
                on: None,
            }),
            // Its review gate may queue a review.
            Operation::Merging(MergingMethod::PreviewMerge {
                workspace: space,
                push: Some(false),
                method: None,
                message: None,
            }),
        ]
    };
    for access in [Access::Full, Access::ReadOnly] {
        let token = manager.operations.issue(&caller(&parent.id, access));
        let mut allowed = Vec::new();
        for mut operation in operations(&child.id) {
            let authorized = authorize(&manager, Some(&token), &mut operation).await;
            allowed.push(authorized.is_ok());
        }
        let expected = match access {
            Access::Full => [true, true, true, true, true],
            _ => [true, true, false, false, false],
        };
        assert_eq!(allowed, expected, "{access:?}");
    }
}

/// Every scope lists the repositories it sees, as `shoal repo ls` does,
/// however little else it may do.
#[tokio::test]
async fn every_scope_lists_repositories() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repository = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repository.id, "listing".into(), None, None, None)
        .await
        .unwrap();
    for access in [Access::ReadOnly] {
        let token = (manager.operations).issue(&caller(&workspace.id, access));
        let mut listing = Operation::Repository(RepositoryMethod::RepositoryListing);
        let authorized = authorize(&manager, Some(&token), &mut listing).await;
        assert!(authorized.is_ok(), "{access:?}: {authorized:?}");
    }
}
