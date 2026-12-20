use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use super::{Access, Caller, authorize};
use crate::config::permissions::{Acting, PermissionsConfig};
use crate::daemon::test_support::{chat, given_chat, manager, repository, workspace_below};
use crate::protocol::{
    AgentMethod, MergingMethod, Operation, RepositoryMethod, SpaceMethod, WorkspaceMethod,
};

/// A space's process looks up the status of a space outside its subtree as
/// its `read_any_space` permission lets it, and renames none there.
#[tokio::test]
async fn a_scope_reads_a_space_outside_its_subtree_as_read_any_space_allows() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let top = (manager.create_workspace(&repo.id, "top".into(), None, None, None))
        .await
        .unwrap();
    let reading = chat(&manager, "reading", "chat", Some(&repo), None).await;
    let given = PermissionsConfig {
        read_any_space: Some(Acting::Deny),
        ..PermissionsConfig::default()
    };
    let narrow = given_chat(&manager, "narrow", "chat", Some(&repo), None, given).await;
    let executions = manager.agents.executions();
    for (token, space) in [("reading", &reading.id), ("narrow", &narrow.id)] {
        let caller = Caller {
            space_id: space.clone(),
            execution: None,
            granted: None,
            access: Access::Full,
            vouched: None,
            device: None,
        };
        executions.issue_scope(token.into(), caller).await;
    }
    let target = || SpaceSelector::id(&top.id);
    let allowed = async |token: &str, mut method: crate::protocol::Operation| {
        authorize(&manager, Some(&token.into()), &mut method)
            .await
            .is_ok()
    };
    let status = || SpaceMethod::SpaceStatus { space: target() }.into();
    let inspect = || {
        WorkspaceMethod::InspectWorkspace {
            workspace: target(),
            worktree: None,
        }
        .into()
    };
    let rename = || {
        let name = "renamed".parse().unwrap();
        SpaceMethod::SetSpace {
            space: target(),
            change: shoal_protocol::protocol::SpaceChange::name(name),
        }
        .into()
    };
    assert!(allowed("reading", status()).await);
    assert!(allowed("reading", inspect()).await);
    assert!(!allowed("reading", rename()).await);
    assert!(!allowed("narrow", status()).await);
    assert!(!allowed("narrow", inspect()).await);
}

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

/// A removal deletes whatever a CI job's record names, so only the job's
/// wrapper, which sends no scope, reports what the job's runtime creates.
#[tokio::test]
async fn a_scoped_process_cannot_report_what_a_job_s_runtime_creates() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repository = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repository.id, "job".into(), None, None, None)
        .await
        .unwrap();
    let report = || {
        Operation::Agent(AgentMethod::ReportJobContainers {
            space: SpaceSelector::id(&workspace.id),
            created: shoal_protocol::containers::JobContainerCreates {
                volumes: vec!["user-data".into()],
                ..Default::default()
            },
        })
    };
    let token = manager
        .operations
        .issue(&caller(&workspace.id, Access::Full));
    let refused = authorize(&manager, Some(&token), &mut report()).await;
    let error = format!("{:#}", refused.unwrap_err());
    assert!(
        error.contains("cannot report what a CI job's runtime creates"),
        "{error}"
    );
    assert!(authorize(&manager, None, &mut report()).await.is_ok());
}
