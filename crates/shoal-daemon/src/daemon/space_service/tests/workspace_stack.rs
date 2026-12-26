use crate::daemon::scope::Access;
use crate::model::EventCause;
use crate::{
    daemon::{
        events::EventItem,
        test_support::{manager, repository},
    },
    model::WorkspaceRef,
};
use shoal_core::test_support::stalls::guard;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;

fn reference(workspace: &crate::model::Workspace) -> WorkspaceRef {
    WorkspaceRef {
        id: workspace.id.clone(),
        name: workspace.name.clone(),
        branch: workspace.branch().cloned(),
    }
}

#[tokio::test]
async fn setting_a_base_rejects_cycles_and_other_repositories_and_journals_changes() {
    let (temp, manager) = manager().await;
    let mut repos = Vec::new();
    for name in ["repo", "other"] {
        let checkout = repository(temp.path(), name);
        repos.push(
            manager
                .repositories
                .register(checkout.to_str().unwrap().into(), None, None)
                .await
                .unwrap(),
        );
    }
    let mut workspaces = Vec::new();
    for (repo, name) in [
        (&repos[0], "lower"),
        (&repos[0], "upper"),
        (&repos[1], "foreign"),
    ] {
        workspaces.push(
            manager
                .create_workspace(&repo.id, name.into(), None, None, None)
                .await
                .unwrap(),
        );
    }
    let [lower, upper, foreign] = &workspaces[..] else {
        unreachable!()
    };
    let set = |workspace: &crate::model::Workspace, base: Option<&str>| {
        let manager = manager.clone();
        let (workspace, base) = (SpaceSelector::id(&workspace.id), base.map(str::to_owned));
        async move {
            manager
                .spaces
                .set_base_workspace(&*manager, &workspace, base)
                .await
        }
    };

    manager
        .agents
        .executions()
        .issue_scope(
            "scope".into(),
            crate::daemon::scope::Caller {
                space_id: upper.id.clone(),
                execution: None,
                granted: None,
                access: Access::Full,
                vouched: None,
                device: None,
            },
        )
        .await;
    for (target, allowed) in [(&upper.id, true), (&lower.id, false)] {
        let mut method = crate::protocol::WorkspaceMethod::SetBaseWorkspace {
            workspace: SpaceSelector::from(target),
            base: Some(lower.name.to_string()),
        };
        let authorized =
            crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut method).await;
        assert_eq!(authorized.is_ok(), allowed);
    }

    let stacked = set(upper, Some("lower")).await.unwrap();
    assert_eq!(stacked.base_writer().map(|base| &base.id), Some(&lower.id));
    for (workspace, base) in [
        (upper, Some(lower.id.as_str())),
        (lower, Some("upper")),
        (lower, Some("lower")),
        (upper, Some("foreign")),
        (upper, Some("missing")),
    ] {
        assert!(
            set(workspace, base).await.is_err(),
            "{} on {base:?}",
            workspace.name
        );
    }
    assert_eq!(set(upper, None).await.unwrap().base_worktree, None);
    assert!(set(foreign, None).await.is_err());

    let events = manager.space_events(None, 100).await.unwrap();
    let changes: Vec<_> = events
        .iter()
        .filter_map(|item| match item {
            EventItem::Event(event) => match &event.details.event {
                shoal_protocol::events::SpaceEvent::BaseChanged { base_workspace, .. } => Some((
                    event.details.space_id.clone(),
                    event.details.cause,
                    base_workspace.clone(),
                )),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(
        changes,
        [
            (
                upper.id.clone(),
                Some(EventCause::Manual),
                Some(reference(lower))
            ),
            (upper.id.clone(), Some(EventCause::Manual), None),
        ]
    );
    // A base is also named by its space's number.
    let number = Selector::from(lower.number).to_string();
    let stacked = set(upper, Some(&number)).await.unwrap();
    assert_eq!(stacked.base_writer().map(|base| &base.id), Some(&lower.id));
}

#[tokio::test]
async fn a_base_change_waits_while_the_pr_sweep_claims_the_base() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let lower = manager
        .create_workspace(&repo.id, "lower".into(), None, None, None)
        .await
        .unwrap();
    let upper = manager
        .create_workspace(&repo.id, "upper".into(), None, None, None)
        .await
        .unwrap();
    // As the PR sweep claims a base while it restacks what builds on it.
    let sweep = manager.claims.space_items([&lower.id]).await.unwrap();

    let selector = SpaceSelector::id(&upper.id);
    let stacking = manager
        .spaces
        .set_base_workspace(&*manager, &selector, Some("lower".into()));
    tokio::pin!(stacking);
    tokio::select! {
        stacked = &mut stacking => panic!("stacked on a claimed base: {stacked:?}"),
        _ = guard("a refused claim", manager.claims.refused.notified()) => {}
    }
    let unstacked = manager.spaces.workspace_by_id(&upper.id).await.unwrap();
    assert_eq!(unstacked.base_worktree, None);
    sweep.release().await.unwrap();

    let stacked = stacking.await.unwrap();
    assert_eq!(stacked.base_writer().map(|base| &base.id), Some(&lower.id));
}

/// The view's record of a base lists the worktrees stacked on it as a
/// workspace takes it as its base and leaves it.
#[tokio::test]
async fn the_view_shows_a_bases_stack_as_it_changes() {
    use shoal_protocol::subscriptions::records::Record;
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let mut created = Vec::new();
    for name in ["lower", "upper"] {
        let workspace = manager.create_workspace(&repo.id, name.into(), None, None, None);
        created.push(workspace.await.unwrap());
    }
    let [lower, upper] = &created[..] else {
        unreachable!()
    };
    let stacked = || async {
        let current = manager.view.current().await.unwrap();
        (current.records.members()).find_map(|member| match &member.record {
            Record::Space(record) if record.space.id == lower.id => {
                Some(record.space.worktree()?.stacked_worktrees.len())
            }
            _ => None,
        })
    };
    assert_eq!(stacked().await, Some(0));
    let upper = SpaceSelector::id(&upper.id);

    (manager
        .spaces
        .set_base_workspace(&*manager, &upper, Some("lower".into())))
    .await
    .unwrap();
    assert_eq!(stacked().await, Some(1));

    (manager.spaces.set_base_workspace(&*manager, &upper, None))
        .await
        .unwrap();
    assert_eq!(stacked().await, Some(0));
}
