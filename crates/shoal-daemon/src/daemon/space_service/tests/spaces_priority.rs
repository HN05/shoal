use crate::daemon::scope::Access;
use crate::daemon::scope::Caller;
use crate::daemon::spaces::priority::*;
use shoal_protocol::{priority::Priority, space_names::SpaceSelector};

use crate::daemon::test_support::{manager, repository};

/// What preparing a started workspace does in the tests: nothing more.
fn bare() -> crate::daemon::starts::Preparing<crate::protocol::operations::LaunchRequest> {
    crate::daemon::starts::Preparing {
        issue: None,
        claim: Default::default(),
        pr: None,
        agent: None,
        waiting: None,
        queue_entry: None,
        blockers: Default::default(),
        unfollowed: false,
        env: None,
    }
}
#[tokio::test]
async fn a_started_or_split_workspace_records_the_priority_it_is_given() {
    use crate::daemon::starts::{Child, Opening};
    use crate::protocol::operations::WorkspaceStart;
    use shoal_protocol::protocol::CreationOptions;
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let options = CreationOptions {
        priority: Some(Priority::URGENT),
        ..Default::default()
    };
    let opening = |name: &str| Opening {
        start: WorkspaceStart::Name(name.into()),
        base: Some("HEAD".into()),
        new: crate::daemon::workspace::NewWorkspace {
            options: options.clone(),
            ..Default::default()
        },
        parent: shoal_ids::space_ids::SpaceId::root(),
    };
    let started = manager
        .spaces
        .start_workspace(
            &manager.daemon(),
            (&repo.id).into(),
            opening("started"),
            bare(),
            Caller::root(),
        )
        .await
        .unwrap();
    let _worker = crate::daemon::operations::fake::take(started.operation.as_deref().unwrap());
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), Some("HEAD".into()), None, None)
        .await
        .unwrap();
    let split = Child {
        name: Some("split".into()),
        copy: None,
        base: None,
        options: options.clone(),
    };
    let split = manager
        .spaces
        .start_child(
            &manager.daemon(),
            &SpaceSelector::id(&parent.id),
            split,
            bare(),
            Caller::root(),
        )
        .await
        .unwrap();
    let _split_worker = crate::daemon::operations::fake::take(split.operation.as_deref().unwrap());
    for workspace in [&started.workspace, &split.workspace] {
        let id = workspace.id.clone();
        let stored = current(&manager.store.state(), &id);
        assert_eq!(stored, Priority::URGENT);
    }
    // The parent's agent has the default priority, below urgent.
    let caller = Caller {
        space_id: parent.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let refused = manager
        .spaces
        .start_workspace(
            &manager.daemon(),
            (&repo.id).into(),
            opening("refused"),
            bare(),
            &caller,
        )
        .await;
    let refused = refused.err().unwrap().to_string();
    assert!(refused.contains("priority"), "{refused}");
}

#[tokio::test]
async fn a_reopened_workspace_keeps_its_priority_unless_one_is_asked_for() {
    use crate::daemon::starts::Opening;
    use crate::protocol::operations::WorkspaceStart;
    use shoal_protocol::protocol::CreationOptions;
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), Some("HEAD".into()), None, None)
        .await
        .unwrap();
    (manager.spaces.set_space(
        &*manager,
        Caller::root(),
        &SpaceSelector::id(&parent.id),
        shoal_protocol::protocol::SpaceChange::priority(Priority::LOW),
    ))
    .await
    .unwrap();
    let opening = |start, priority, base: Option<&str>| Opening {
        start,
        base: base.map(Into::into),
        new: crate::daemon::workspace::NewWorkspace {
            options: CreationOptions {
                priority,
                ..Default::default()
            },
            ..Default::default()
        },
        parent: parent.id.clone(),
    };
    let child = manager
        .spaces
        .start_workspace(
            &manager.daemon(),
            (&repo.id).into(),
            opening(
                WorkspaceStart::Name("child".into()),
                Some(Priority::URGENT),
                Some("HEAD"),
            ),
            bare(),
            Caller::root(),
        )
        .await
        .unwrap();
    let _worker = crate::daemon::operations::fake::take(child.operation.as_deref().unwrap());
    let selector = SpaceSelector::id(&child.workspace.id);
    manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await
        .unwrap();
    let caller = Caller {
        space_id: parent.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let branch = child.workspace.branch().cloned().unwrap();
    let reopened = manager
        .spaces
        .start_workspace(
            &manager.daemon(),
            (&repo.id).into(),
            opening(WorkspaceStart::Branch(branch.into()), None, None),
            bare(),
            &caller,
        )
        .await
        .unwrap();
    assert_eq!(
        reopened.operation, child.operation,
        "the preparation under way covers the reopening"
    );
    assert_eq!(reopened.workspace.id, child.workspace.id);
    let id = child.workspace.id.clone();
    let stored = current(&manager.store.state(), &id);
    assert_eq!(stored, Priority::URGENT);
}
