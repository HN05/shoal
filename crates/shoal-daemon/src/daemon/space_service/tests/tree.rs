use crate::daemon::approvals::ApprovalRequestExt;
use crate::daemon::scope::Access;
use crate::{
    daemon::{
        scope::{Caller, ScopedExecution},
        test_support::{manager, repository},
    },
    model::Workspace,
    protocol::{
        AgentMethod, ApprovalMethod, AssignmentMethod, Operation, PlaceMethod, RemovalMethod,
        ThreadMethod, WorkspaceMethod,
    },
    removal::{InspectionPolicy, UnsavedWork},
};
use shoal_forge_types::items::link::LinkKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::repo::Lifetime;
use shoal_protocol::model::Relation;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::time::UnixTime;
use shoal_selectors::Selector;

mod outside;

#[tokio::test]
async fn workspace_processes_reach_their_subtree_and_split_within_it() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create = |name: &str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let parent = create("parent").await.unwrap();
    let sibling = create("sibling").await.unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    manager
        .agents
        .executions()
        .issue_scope(
            "scope".into(),
            Caller {
                space_id: child.id.clone(),
                execution: Some(ScopedExecution {
                    id: "execution".into(),
                    kind: crate::daemon::executions::ExecutionKind::Command,
                    agent_execution: None,
                }),
                granted: None,
                access: Access::Full,
                vouched: None,
                device: None,
            },
        )
        .await;
    let split = |parent: &str| WorkspaceMethod::CreateChild {
        parent: parent.into(),
        name: "grandchild".into(),
        base: None,
        options: Default::default(),
    };
    for (target, allowed) in [
        (child.id.as_str(), true),
        (parent.id.as_str(), false),
        (sibling.id.as_str(), false),
    ] {
        let authorized =
            crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut split(target))
                .await;
        assert_eq!(authorized.is_ok(), allowed, "{target}");
    }
    // A place's workspace may be removed, so the request names it by ID.
    for (workspace, allowed) in [(&child, true), (&parent, false), (&sibling, false)] {
        let mut close = PlaceMethod::CloseOwnedPlace {
            workspace: workspace.id.clone(),
            place: crate::sessions::Origin::created(crate::sessions::HostName::Rex, "p".into()),
        };
        let authorized =
            crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut close).await;
        assert_eq!(authorized.is_ok(), allowed, "{}", workspace.name);
    }
    let grandchild = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&child.id),
            "grandchild".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let mut done = AssignmentMethod::MarkDone {
        space: SpaceSelector::id(&grandchild.id),
        done: Default::default(),
    };
    crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut done)
        .await
        .unwrap();
    // Targets resolve to the named workspace, not the caller's own.
    assert!(
        matches!(&done, AssignmentMethod::MarkDone { space, .. } if *space == SpaceSelector::id(&grandchild.id))
    );
}

#[tokio::test]
async fn workspace_processes_remove_the_workspaces_below_theirs_that_nothing_holds() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create = |name: &str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let parent = create("parent").await.unwrap();
    let sibling = create("sibling").await.unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let scoped = Caller {
        space_id: parent.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    (manager.agents.executions())
        .issue_scope("scope".into(), scoped.clone())
        .await;
    let check = |space: &str| RemovalMethod::CheckRemoval {
        space: space.into(),
        include_changes: false,
    };
    let remove = |space: &str| RemovalMethod::RemoveSpace {
        space: space.into(),
        unsaved: UnsavedWork::default(),
        keep_user_holds: false,
        above: None,
    };
    // The removal asks for the user's holds once its scope check passes.
    let server = crate::daemon::tests::server(manager.clone());
    let request = |mut method: RemovalMethod| {
        let (manager, server, scoped) = (&manager, &server, &scoped);
        async move {
            crate::daemon::scope::authorize(manager, Some(&"scope".into()), &mut method).await?;
            crate::daemon::requests::handle(server, method.into(), scoped, None).await
        }
    };
    // A check removes nothing, so it takes the caller's own space too.
    for (target, checks, removes) in [
        (child.id.as_str(), true, true),
        (parent.id.as_str(), true, false),
        (sibling.id.as_str(), false, false),
    ] {
        for (mut method, allowed) in [(check(target), checks), (remove(target), removes)] {
            let authorized =
                crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut method).await;
            assert_eq!(authorized.is_ok(), allowed, "{target}: {method:?}");
        }
    }
    let mut own = remove(&parent.name);
    let authorized =
        crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut own).await;
    assert!(authorized.is_err());

    // Removal would release the user's holds.
    manager
        .spaces
        .acquire_hold(
            &*manager,
            &SpaceSelector::id(&child.id),
            "editor".into(),
            None,
            crate::model::HoldPlacer::User,
        )
        .await
        .unwrap();
    // The check refuses too, so a batch refuses before removing any.
    for method in [check(&child.name), remove(&child.name)] {
        assert!(request(method).await.is_err());
    }
    // Removing it would release the holds of the workspaces below it too.
    manager
        .spaces
        .release_hold(
            &*manager,
            &SpaceSelector::id(&child.id),
            "editor".into(),
            crate::model::HoldPlacer::User,
        )
        .await
        .unwrap();
    let grandchild = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&child.id),
            "grandchild".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    manager
        .spaces
        .acquire_hold(
            &*manager,
            &SpaceSelector::id(&grandchild.id),
            "editor".into(),
            None,
            crate::model::HoldPlacer::User,
        )
        .await
        .unwrap();
    assert!(request(remove(&child.name)).await.is_err());
    manager
        .spaces
        .acquire_hold(
            &*manager,
            &SpaceSelector::id(&child.id),
            "editor".into(),
            None,
            crate::model::HoldPlacer::User,
        )
        .await
        .unwrap();
    // So does the removal itself, for a hold acquired after authorization.
    let removed = manager
        .spaces
        .remove_unheld(
            &*manager,
            &SpaceSelector::id(&child.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await;
    assert!(removed.is_err());
    let kept = manager.spaces.workspace_by_id(&child.id).await.unwrap();
    assert_eq!(kept.state, crate::state::WorkspaceState::Ready);
    assert!(kept.path.exists());
}

#[tokio::test]
async fn workspace_processes_stop_and_resume_the_workspaces_below_theirs() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create = |name: &str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let parent = create("parent").await.unwrap();
    let sibling = create("sibling").await.unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let grandchild = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&child.id),
            "grandchild".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    manager
        .agents
        .executions()
        .issue_scope(
            "scope".into(),
            Caller {
                space_id: parent.id.clone(),
                execution: None,
                granted: None,
                access: Access::Full,
                vouched: None,
                device: None,
            },
        )
        .await;
    for workspace in [&child, &grandchild] {
        crate::daemon::test_support::save_last_session(&manager, &workspace.id).await;
    }
    let stop = |workspace: &str, acknowledge_unproven| {
        Operation::from(RemovalMethod::StopSpace {
            space: workspace.into(),
            acknowledge_unproven,
            launches: crate::protocol::QueuedLaunches::Cancel,
            processes: crate::protocol::UntrackedProcesses::Keep,
        })
    };
    // The execution `test_support::save_last_session` saved there.
    let restore_now = |workspace: &str, now| {
        Operation::from(AgentMethod::ResumeAgent {
            space: workspace.into(),
            resume: crate::model::AgentResume {
                executions: [format!("stopped-{workspace}").into()].into(),
                now,
                ..Default::default()
            },
        })
    };
    let restore = |workspace: &str| restore_now(workspace, false);
    for (target, allowed) in [
        (child.id.as_str(), true),
        (grandchild.id.as_str(), true),
        (parent.id.as_str(), false),
        (sibling.id.as_str(), false),
    ] {
        for mut method in [stop(target, false), restore(target)] {
            let authorized =
                crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut method).await;
            assert_eq!(authorized.is_ok(), allowed, "{target}: {method:?}");
        }
        // Only the user starts a restore regardless of the limits.
        let mut now = restore_now(target, true);
        let authorized =
            crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut now).await;
        assert!(authorized.is_err(), "{target}");
    }
    // The child resumes the agents below it, but not its own.
    manager
        .agents
        .executions()
        .issue_scope(
            "child".into(),
            Caller {
                space_id: child.id.clone(),
                execution: None,
                granted: None,
                access: Access::Full,
                vouched: None,
                device: None,
            },
        )
        .await;
    let mut method = restore(grandchild.id.as_str());
    crate::daemon::scope::authorize(&manager, Some(&"child".into()), &mut method)
        .await
        .unwrap();
    let mut method = restore(child.id.as_str());
    assert!(
        crate::daemon::scope::authorize(&manager, Some(&"child".into()), &mut method)
            .await
            .is_err()
    );
    // A scope confirms that an execution Shoal cannot prove ended did in
    // the spaces it reaches, as the user does.
    for (target, allowed) in [(child.id.as_str(), true), (sibling.id.as_str(), false)] {
        let mut acknowledged = stop(target, true);
        let authorized =
            crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut acknowledged)
                .await;
        assert_eq!(authorized.is_ok(), allowed, "{target}");
    }
}

/// A lookup by item or lease finds the spaces that opened the item or hold
/// the lease among those its caller reads, which by default is every space.
#[tokio::test]
async fn scoped_lookups_find_opened_items_and_leases_in_the_spaces_read() {
    let (temp, manager) = manager().await;
    crate::daemon::test_support::configure(&manager, "[resources.lock]\ncapacity = 2\n").await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let sibling = manager
        .create_workspace(&repo.id, "sibling".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let chat = manager
        .start_chat(
            repo.id.clone().into(),
            "planning".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let issue = "https://github.com/owner/repo/issues/7";
    let run = "https://github.com/owner/repo/actions/runs/2765";
    for id in [&child.id, &sibling.id, &chat.id] {
        let id = id.clone();
        manager
            .store
            .write(move |db| {
                let now = UnixTime::now();
                for (kind, url) in [(LinkKind::Issue, issue), (LinkKind::Ci, run)] {
                    let opened = (Relation::Opened, kind, url);
                    shoal_links::records::items::record(db, &id, opened, None, now)?;
                }
                Ok(())
            })
            .await
            .unwrap();
    }
    for workspace in [&child, &sibling] {
        manager
            .leases
            .acquire_resource(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                crate::daemon::resources::ResourceRequest {
                    mode: None,
                    kind: None,
                    pool: "lock".into(),
                    name: workspace.name.to_string(),
                    resource: None,
                    reason: None,
                    queue: false,
                },
                Caller::root(),
            )
            .await
            .unwrap();
    }
    let targets = [
        crate::model::SpaceTarget::Item {
            kind: crate::forge::items::link::LinkKind::Issue,
            input: "7".parse().unwrap(),
        },
        crate::model::SpaceTarget::Item {
            kind: crate::forge::items::link::LinkKind::Ci,
            input: "2765".parse().unwrap(),
        },
        crate::model::SpaceTarget::Item {
            kind: crate::forge::items::link::LinkKind::Ci,
            input: run.parse().unwrap(),
        },
        crate::model::SpaceTarget::Resource {
            name: "lock".into(),
        },
    ];
    for target in &targets {
        // The chat opened the items too, but holds no lease.
        let mut expected = vec![child.id.as_str(), sibling.id.as_str()];
        if matches!(target, crate::model::SpaceTarget::Item { .. }) {
            expected.push(chat.id.as_str());
        }
        expected.sort_unstable();
        for caller in [&Caller::of_space(parent.id.clone()), Caller::root()] {
            let found = (manager.spaces.find_spaces(&*manager, caller, target))
                .await
                .unwrap();
            let mut found: Vec<_> = (found.spaces.iter())
                .map(|space| space.id.as_str())
                .collect();
            found.sort_unstable();
            assert_eq!(found, expected, "{target:?}");
        }
    }
}

#[tokio::test]
async fn coordinating_agents_receive_their_childrens_events_instead_of_the_user() {
    use crate::{daemon::notifications::AlertKind, state::AgentState};
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let helper = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "helper".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let user = || async {
        manager
            .notifications
            .list(false, 100)
            .await
            .unwrap()
            .into_iter()
            .map(|n| n.message)
            .collect::<Vec<_>>()
    };
    let received = || async {
        manager
            .agents
            .agent_messages(&*manager, &SpaceSelector::id(&parent.id))
            .await
            .unwrap()
            .into_iter()
            .map(|m| m.text())
            .collect::<Vec<_>>()
    };
    manager
        .agents
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&child.id),
            AgentState::Working,
            None,
            None,
        )
        .await
        .unwrap();
    // Without an agent above, the user hears the child's agent.
    manager
        .coordination
        .send_alert(
            &*manager,
            &crate::daemon::test_support::caller_in(&SpaceSelector::id(&child.id)),
            crate::protocol::AlertTarget::Up,
            "first".into(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
    assert_eq!(user().await, ["first"]);

    manager
        .agents
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&parent.id),
            AgentState::Working,
            None,
            None,
        )
        .await
        .unwrap();
    manager
        .coordination
        .send_alert(
            &*manager,
            &crate::daemon::test_support::caller_in(&SpaceSelector::id(&child.id)),
            crate::protocol::AlertTarget::Up,
            "second".into(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
    // A child without an agent of its own is the coordinator's own work.
    manager
        .coordination
        .send_alert(
            &*manager,
            &crate::daemon::test_support::caller_in(&SpaceSelector::id(&helper.id)),
            crate::protocol::AlertTarget::Up,
            "from the parent".into(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
    // The daemon's events about a child's agent reach the coordinator.
    manager
        .coordination
        .notify_space(
            &*manager,
            &helper.name,
            &helper.id,
            AlertKind::AgentExited,
            "claude exited",
        )
        .await;
    assert_eq!(
        received().await,
        [
            format!("{} child: second", Selector::from(child.number)),
            format!("{} helper: claude exited", Selector::from(helper.number))
        ]
    );
    assert_eq!(user().await, ["first", "from the parent"]);
}

#[tokio::test]
async fn coordinating_agents_answer_and_message_the_workspaces_below_them() {
    use crate::state::AgentState;
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create = |name: &str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let parent = create("parent").await.unwrap();
    let sibling = create("sibling").await.unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    for workspace in [&parent, &child] {
        manager
            .agents
            .set_agent_state(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                AgentState::Working,
                None,
                None,
            )
            .await
            .unwrap();
    }
    let ask = crate::daemon::test_support::ask;
    let below = ask(&manager, &child.id, "Use SQLite?").await;
    let own = ask(&manager, &parent.id, "Merge now?").await;
    let beside = ask(&manager, &sibling.id, "Rename it?").await;
    // Only the thread opened below the parent reaches it.
    let messages = manager
        .agents
        .agent_messages(&*manager, &SpaceSelector::id(&parent.id))
        .await
        .unwrap();
    assert_eq!(messages.len(), 1, "{messages:?}");
    manager
        .agents
        .executions()
        .issue_scope(
            "scope".into(),
            Caller {
                space_id: parent.id.clone(),
                execution: None,
                granted: None,
                access: Access::Full,
                vouched: None,
                device: None,
            },
        )
        .await;
    for (workspace, allowed) in [(&child, true), (&parent, false), (&sibling, false)] {
        let name = || SpaceSelector::id(&workspace.id);
        let methods = [
            AgentMethod::SpaceAgents { space: name() },
            AgentMethod::CheckInterrupt { space: name() },
            AgentMethod::InterruptTurns {
                space: name(),
                expected: None,
            },
        ];
        for mut method in methods {
            let authorized =
                crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut method).await;
            assert_eq!(authorized.is_ok(), allowed, "{} {method:?}", workspace.name);
        }
        let mut alert = crate::protocol::AlertMethod::SendAlert {
            from: None,
            to: crate::protocol::AlertTarget::Space { space: name() },
            message: "Rebase onto main".into(),
            attachments: Vec::new(),
            written_in: WrittenIn::HERE,
        };
        let authorized =
            crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut alert).await;
        assert_eq!(authorized.is_ok(), allowed, "{} {alert:?}", workspace.name);
    }
    // It posts in the thread it holds and in its own, but not in a
    // sibling's.
    let scoped = crate::daemon::test_support::caller_in(&SpaceSelector::id(&parent.id));
    for (thread, allowed) in [(&below, true), (&own, true), (&beside, false)] {
        let post = shoal_protocol::threads::NewPost {
            text: "Yes".into(),
            ..Default::default()
        };
        let number = shoal_protocol::threads::ThreadNumber::Full(thread.number);
        let posted = manager
            .coordination
            .post_to_thread(
                &*manager,
                &scoped,
                number,
                post,
                Vec::new(),
                Vec::new(),
                Vec::new(),
                &WrittenIn::HERE,
            )
            .await;
        assert_eq!(posted.is_ok(), allowed, "{}", thread.name);
    }
}

#[tokio::test]
async fn tracked_agents_without_turn_states_coordinate_and_report() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    // Custom and Happy agents report no turn state; the daemon tracks them.
    let mut connections = Vec::new();
    for workspace in [&parent, &child] {
        let started = manager
            .agents
            .begin_execution(
                &*manager,
                workspace.id.as_str(),
                None,
                crate::daemon::executions::ExecutionKind::Command,
                Caller::root(),
            )
            .await
            .unwrap();
        manager
            .agents
            .track_agent(
                &*manager,
                &started.plan.id,
                &shoal_protocol::executions::TrackedAgent::named("droid"),
                &workspace.id,
                &workspace.name,
                false,
                std::time::Duration::ZERO,
            )
            .await;
        connections.push(started.stop);
    }
    manager
        .coordination
        .send_alert(
            &*manager,
            &crate::daemon::test_support::caller_in(&SpaceSelector::id(&child.id)),
            crate::protocol::AlertTarget::Up,
            "done with the API".into(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
    let received = manager
        .agents
        .agent_messages(&*manager, &SpaceSelector::id(&parent.id))
        .await
        .unwrap();
    assert_eq!(
        received[0].text(),
        format!("{} child: done with the API", Selector::from(child.number))
    );
    assert!(
        manager
            .notifications
            .list(false, 10)
            .await
            .unwrap()
            .is_empty()
    );
    // The child's own agent receives its activity instead of the parent's.
    assert!(
        manager
            .spaces
            .delegated_spaces(&*manager, &parent.id)
            .await
            .unwrap()
            .is_empty()
    );
}

/// A repository and a workspace `parent` in it with a tracked agent.
async fn parent_with_agent(
    manager: &std::sync::Arc<crate::daemon::Manager>,
    root: &std::path::Path,
) -> (crate::model::Repository, Workspace) {
    let checkout = repository(root, "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    crate::daemon::test_support::track_agent(manager, &parent).await;
    (repo, parent)
}

/// The names of the spaces whose activity the agent of `parent` receives.
async fn delegated_names(manager: &crate::daemon::Manager, parent: &Workspace) -> Vec<String> {
    (manager
        .spaces
        .delegated_spaces(manager, &parent.id)
        .await
        .unwrap())
    .into_iter()
    .map(|space| space.name.to_string())
    .collect()
}

#[tokio::test]
async fn a_stopped_chat_keeps_its_activity_until_its_agent_is_discarded() {
    use crate::daemon::test_support::{chat, discard_agent, save_last_session};
    let (temp, manager) = manager().await;
    let (repo, parent) = parent_with_agent(&manager, temp.path()).await;
    let notes = chat(&manager, "notes", "chat", Some(&repo), Some(&parent.id)).await;
    manager.agents.end_executions(&*manager, &notes.id).await;
    save_last_session(&manager, &notes.id).await;
    assert!(delegated_names(&manager, &parent).await.is_empty());
    discard_agent(&manager, &notes.id).await;
    assert_eq!(delegated_names(&manager, &parent).await, ["notes"]);
}

#[tokio::test]
async fn a_workspaces_activity_reaches_its_coordinator_once_its_agent_is_discarded() {
    use crate::daemon::test_support::{discard_agent, save_last_session};
    let (temp, manager) = manager().await;
    let (_, parent) = parent_with_agent(&manager, temp.path()).await;
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    save_last_session(&manager, &child.id).await;
    assert!(delegated_names(&manager, &parent).await.is_empty());
    discard_agent(&manager, &child.id).await;
    assert_eq!(delegated_names(&manager, &parent).await, ["child"]);
}

#[tokio::test]
async fn a_stopped_agent_keeps_its_workspaces_activity() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let started = manager
        .agents
        .begin_execution(
            &*manager,
            child.id.as_str(),
            None,
            crate::daemon::executions::ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    // An agent without turn reports, which protection stops.
    manager
        .agents
        .track_agent(
            &*manager,
            &started.plan.id,
            &shoal_protocol::executions::TrackedAgent::named("droid"),
            &child.id,
            &child.name,
            true,
            std::time::Duration::ZERO,
        )
        .await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                crate::daemon::overload::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    let delegated = manager
        .spaces
        .delegated_spaces(&*manager, &parent.id)
        .await
        .unwrap();
    assert!(delegated.is_empty(), "a stopped agent keeps its activity");
    manager
        .agents
        .queue_agent_restore(&*manager, &started.plan.id)
        .await
        .unwrap();
    assert!(
        manager
            .spaces
            .delegated_spaces(&*manager, &parent.id)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn approval_requests_go_to_the_direct_parent_which_approves_only_with_a_grant() {
    use crate::{
        daemon::approvals::{ApprovalRequest, DecisionStatus, Specification, Target},
        state::AgentState,
    };
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let root = manager
        .create_workspace(&repo.id, "root".into(), None, None, None)
        .await
        .unwrap();
    let parent = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&root.id),
            "parent".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    for workspace in [&root, &parent, &child] {
        manager
            .agents
            .set_agent_state(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                AgentState::Working,
                None,
                None,
            )
            .await
            .unwrap();
    }
    let secret = |workspace: &Workspace| {
        ApprovalRequest::new(
            &workspace.id,
            Target::Secret("token".into()),
            "default",
            Specification::Secret(shoal_protocol::approvals::SecretSpecification {
                value: shoal_protocol::config::value::Value::Cmd {
                    cmd: vec!["token-source".into()],
                    on: None,
                },
                tools: vec![],
            }),
            Lifetime::Workspace,
            Some("Publish the package"),
        )
    };
    // The root holds a grant for the secret; the parent does not.
    let granted = manager
        .coordination
        .request_approval(secret(&root))
        .await
        .unwrap()
        .unwrap();
    manager
        .coordination
        .decide_approval(
            &*manager,
            granted.number,
            true,
            None,
            Default::default(),
            None,
        )
        .await
        .unwrap();
    let requested = manager
        .coordination
        .request_approval(secret(&child))
        .await
        .unwrap()
        .unwrap();
    manager
        .coordination
        .notify_approval(&*manager, &requested)
        .await;
    let routed = manager
        .coordination
        .approval_request(requested.number)
        .await
        .unwrap()
        .unwrap();
    // The direct parent decides, whether or not it holds a grant.
    assert_eq!(routed.decider.as_ref(), Some(&parent.id));
    // The deciding workspace lists and counts the request beside its own;
    // the root lists only its grant.
    let listed = |workspace: &Workspace| {
        let id = workspace.id.clone();
        let manager = &manager;
        async move {
            let requests = manager
                .coordination
                .approval_requests(&**manager, Some(&SpaceSelector::id(&id)))
                .await
                .unwrap();
            let pending = manager
                .store
                .read(move |db| crate::daemon::approvals::pending_count(db, &id))
                .await
                .unwrap();
            let numbers: Vec<_> = requests.iter().map(|request| request.number).collect();
            (numbers, pending)
        }
    };
    assert_eq!(listed(&parent).await, (vec![requested.number], 1));
    assert_eq!(listed(&root).await, (vec![granted.number], 0));
    let messages = |workspace: &Workspace| {
        let id = workspace.id.clone();
        let manager = &manager;
        async move {
            manager
                .agents
                .agent_messages(&**manager, &SpaceSelector::id(&id))
                .await
                .unwrap()
                .into_iter()
                .map(|message| message.message)
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(messages(&parent).await.len(), 1);
    let user = || async {
        manager
            .notifications
            .list(false, 10)
            .await
            .unwrap()
            .into_iter()
            .filter(|n| n.kind == crate::daemon::notifications::AlertKind::ApprovalRequested)
            .count()
    };
    assert_eq!(user().await, 0);

    // Only the stored decider decides it; a shown request claiming another
    // decider changes nothing.
    for (workspace, allowed) in [(&root, false), (&parent, true)] {
        manager
            .agents
            .executions()
            .issue_scope(
                format!("scope-{}", workspace.name).into(),
                Caller {
                    space_id: workspace.id.clone(),
                    execution: None,
                    granted: None,
                    access: Access::Full,
                    vouched: None,
                    device: None,
                },
            )
            .await;
        let mut forged = routed.clone();
        forged.decider = Some(workspace.id.clone());
        let mut decide = ApprovalMethod::DecideApproval {
            details: Default::default(),
            number: requested.number.into(),
            approve: true,
            shown: Some(Box::new(forged)),
            env: None,
        };
        let authorized = crate::daemon::scope::authorize(
            &manager,
            Some(&format!("scope-{}", workspace.name).into()),
            &mut decide,
        )
        .await;
        assert_eq!(authorized.is_ok(), allowed, "{}", workspace.name);
    }
    // Only the decider decides, and without a grant the parent may only
    // deny or pass it up.
    for workspace in [&root, &parent] {
        let decided = manager
            .coordination
            .decide_routed_approval(
                &*manager,
                &Caller::of_space(workspace.id.clone()),
                requested.number,
                true,
                None,
                Default::default(),
            )
            .await;
        assert!(decided.is_err(), "{}", workspace.name);
    }

    // Passed up, it reaches the root, and from the root the user; repeating
    // the request does not route it again. The requester's agent exiting
    // since it was routed changes nothing about who is above its decider.
    let requester = child.id.clone();
    manager
        .store
        .write(move |db| {
            shoal_agents::turn_state::store::forget(db, &requester);
            Ok(())
        })
        .await
        .unwrap();
    let told = messages(&root).await.len();
    let escalated = manager
        .coordination
        .escalate_approval(
            &*manager,
            Caller::root(),
            &SpaceSelector::id(&parent.id),
            requested.number,
            None,
        )
        .await
        .unwrap();
    assert_eq!(escalated.decider.as_ref(), Some(&root.id));
    assert_eq!(messages(&root).await.len(), told + 1);
    let escalated = manager
        .coordination
        .escalate_approval(
            &*manager,
            Caller::root(),
            &SpaceSelector::id(&root.id),
            requested.number,
            None,
        )
        .await
        .unwrap();
    assert_eq!(escalated.decider, None);
    assert_eq!(escalated.status, DecisionStatus::Pending);
    assert_eq!(user().await, 1);
    assert!(
        manager
            .coordination
            .escalate_approval(
                &*manager,
                Caller::root(),
                &SpaceSelector::id(&root.id),
                requested.number,
                None
            )
            .await
            .is_err()
    );
    manager
        .coordination
        .notify_approval(&*manager, &escalated)
        .await;
    // A snapshot from before the routing, as a concurrent acquisition holds,
    // does not route it again either.
    assert!(!requested.routed);
    manager
        .coordination
        .notify_approval(&*manager, &requested)
        .await;
    let again = manager
        .coordination
        .approval_request(requested.number)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(again.decider, None);
}

#[tokio::test]
async fn a_request_passed_up_to_a_full_inbox_reports_the_user_deciding() {
    use crate::{
        daemon::approvals::{ApprovalRequest, Specification, Target},
        state::AgentState,
    };
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let root = manager
        .create_workspace(&repo.id, "root".into(), None, None, None)
        .await
        .unwrap();
    let parent = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&root.id),
            "parent".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    for workspace in [&root, &parent, &child] {
        manager
            .agents
            .set_agent_state(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                AgentState::Working,
                None,
                None,
            )
            .await
            .unwrap();
    }
    let requested = manager
        .coordination
        .request_approval(ApprovalRequest::new(
            &child.id,
            Target::Secret("token".into()),
            "default",
            Specification::Secret(shoal_protocol::approvals::SecretSpecification {
                value: shoal_protocol::config::value::Value::Cmd {
                    cmd: vec!["token-source".into()],
                    on: None,
                },
                tools: vec![],
            }),
            Lifetime::Workspace,
            Some("Publish the package"),
        ))
        .await
        .unwrap()
        .unwrap();
    manager
        .coordination
        .notify_approval(&*manager, &requested)
        .await;
    // The root cannot be told, so passing it up gives it to the user, as
    // the reply says.
    let mut n = 0;
    while manager
        .coordination
        .send_space_message(
            &*manager,
            Caller::root(),
            &SpaceSelector::id(&root.id),
            format!("note {n}"),
            Vec::new(),
        )
        .await
        .is_ok()
    {
        n += 1;
    }
    let escalated = manager
        .coordination
        .escalate_approval(
            &*manager,
            Caller::root(),
            &SpaceSelector::id(&parent.id),
            requested.number,
            None,
        )
        .await
        .unwrap();
    assert_eq!(escalated.decider, None);
}

#[tokio::test]
async fn a_request_withdrawn_once_given_back_notifies_nobody() {
    use crate::{
        daemon::{
            approvals::{ApprovalRequest, Specification, Target},
            notifications::AlertKind,
            test_support::{chat, working_below},
        },
        model::Repository,
    };
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo: Repository = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = chat(&manager, "planning", "chat", Some(&repo), None).await;
    let worker = working_below(&manager, &repo, "worker", &chat.id, "worker").await;
    let requested = manager
        .coordination
        .request_approval(ApprovalRequest::new(
            &worker.id,
            Target::Secret("token".into()),
            "default",
            Specification::Secret(shoal_protocol::approvals::SecretSpecification {
                value: shoal_protocol::config::value::Value::Cmd {
                    cmd: vec!["token-source".into()],
                    on: None,
                },
                tools: vec![],
            }),
            Lifetime::Workspace,
            Some("Publish the package"),
        ))
        .await
        .unwrap()
        .unwrap();
    manager
        .coordination
        .notify_approval(&*manager, &requested)
        .await;
    // Released as an ending chat releases it, then withdrawn before it
    // passes on.
    let id = chat.id.clone();
    let released = manager
        .store
        .write(move |tx| crate::daemon::approvals::release_decided_by(tx, &id))
        .await
        .unwrap();
    assert_eq!(released.requests.len(), 1);
    manager
        .coordination
        .withdraw_approval(&*manager, &SpaceSelector::id(&worker.id), requested.number)
        .await
        .unwrap();
    manager
        .coordination
        .pass_on_released(&*manager, &released)
        .await;
    let asked = manager
        .notifications
        .list(false, 10)
        .await
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == AlertKind::ApprovalRequested)
        .count();
    assert_eq!(asked, 0);
}

#[tokio::test]
async fn a_stopped_chat_leaves_its_workspaces_requests_to_the_user() {
    use crate::{
        daemon::approvals::{ApprovalRequest, Specification, Target},
        state::AgentState,
    };
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(
            repo.id.clone().into(),
            "planning".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let worker = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    manager
        .spaces
        .assign_parent(&*manager, &worker.id, chat.id.clone())
        .await
        .unwrap();
    manager
        .agents
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&worker.id),
            AgentState::Working,
            None,
            None,
        )
        .await
        .unwrap();
    // Stopped, the chat keeps its workspace but has no agent to tell.
    manager.agents.end_executions(&*manager, &chat.id).await;
    let requested = manager
        .coordination
        .request_approval(ApprovalRequest::new(
            &worker.id,
            Target::Secret("token".into()),
            "default",
            Specification::Secret(shoal_protocol::approvals::SecretSpecification {
                value: shoal_protocol::config::value::Value::Cmd {
                    cmd: vec!["token-source".into()],
                    on: None,
                },
                tools: vec![],
            }),
            Lifetime::Workspace,
            Some("Publish the package"),
        ))
        .await
        .unwrap()
        .unwrap();
    manager
        .coordination
        .notify_approval(&*manager, &requested)
        .await;
    let routed = manager
        .coordination
        .approval_request(requested.number)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(routed.decider, None);
}

#[tokio::test]
async fn a_chat_whose_agent_stops_gives_the_requests_it_decides_back_to_the_user() {
    use crate::{
        daemon::{
            approvals::{ApprovalRequest, Specification, Target},
            notifications::AlertKind,
        },
        state::AgentState,
    };
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(
            repo.id.clone().into(),
            "planning".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let worker = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    manager
        .spaces
        .assign_parent(&*manager, &worker.id, chat.id.clone())
        .await
        .unwrap();
    manager
        .agents
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&worker.id),
            AgentState::Working,
            None,
            None,
        )
        .await
        .unwrap();
    let requested = manager
        .coordination
        .request_approval(ApprovalRequest::new(
            &worker.id,
            Target::Secret("token".into()),
            "default",
            Specification::Secret(shoal_protocol::approvals::SecretSpecification {
                value: shoal_protocol::config::value::Value::Cmd {
                    cmd: vec!["token-source".into()],
                    on: None,
                },
                tools: vec![],
            }),
            Lifetime::Workspace,
            Some("Publish the package"),
        ))
        .await
        .unwrap()
        .unwrap();
    manager
        .coordination
        .notify_approval(&*manager, &requested)
        .await;
    let routed = manager
        .coordination
        .approval_request(requested.number)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(routed.decider.as_ref(), Some(&chat.id));

    // Stopped after the request reached it, the chat decides it no more.
    manager.agents.end_executions(&*manager, &chat.id).await;
    let given_back = manager
        .coordination
        .approval_request(requested.number)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(given_back.decider, None);
    let asked = manager
        .notifications
        .list(false, 10)
        .await
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == AlertKind::ApprovalRequested)
        .count();
    assert_eq!(asked, 1);
}

#[tokio::test]
async fn a_chat_decides_its_workspaces_requests_until_it_ends() {
    use crate::{
        daemon::{
            approvals::{ApprovalRequest, Specification, Target},
            notifications::AlertKind,
        },
        state::AgentState,
    };
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(
            repo.id.clone().into(),
            "planning".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    // The chat opened the root, which has no agent of its own, so the
    // child's requests skip it.
    let root = manager
        .create_workspace(&repo.id, "root".into(), None, None, None)
        .await
        .unwrap();
    manager
        .spaces
        .assign_parent(&*manager, &root.id, chat.id.clone())
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&root.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    manager
        .agents
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&child.id),
            AgentState::Working,
            None,
            None,
        )
        .await
        .unwrap();
    let requested = manager
        .coordination
        .request_approval(ApprovalRequest::new(
            &child.id,
            Target::Secret("token".into()),
            "default",
            Specification::Secret(shoal_protocol::approvals::SecretSpecification {
                value: shoal_protocol::config::value::Value::Cmd {
                    cmd: vec!["token-source".into()],
                    on: None,
                },
                tools: vec![],
            }),
            Lifetime::Workspace,
            Some("Publish the package"),
        ))
        .await
        .unwrap()
        .unwrap();
    manager
        .coordination
        .notify_approval(&*manager, &requested)
        .await;
    let routed = manager
        .coordination
        .approval_request(requested.number)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(routed.decider.as_ref(), Some(&chat.id));
    let told = manager
        .agents
        .agent_messages(&*manager, &SpaceSelector::id(&chat.id))
        .await
        .unwrap();
    assert!(!told.is_empty());
    // A malformed record of another space's history, its own or one its
    // repository owns, leaves the chat's requests readable.
    let (other, repository) = (child.id.clone(), Some(child.repository_id().clone()));
    let repository = repository.expect("the child is in a repository");
    manager
        .store
        .write(move |db| {
            let number = |item| shoal_protocol::item_numbers::ItemNumber {
                space: shoal_ids::space_ids::SpaceNumber::new(0),
                item,
            };
            let coordination = shoal_coordination::test_support::access_request;
            coordination(
                db,
                "broken",
                &other,
                ("secret/other", "default"),
                number(99),
            )?;
            shoal_coordination::test_support::issue_proposal(
                db,
                "broken-issue",
                &repository,
                &other,
                number(98),
            )?;
            shoal_coordination::test_support::corrupt_request(db, "broken")?;
            shoal_coordination::test_support::corrupt_request(db, "broken-issue")?;
            Ok(())
        })
        .await
        .unwrap();
    let listed = manager
        .coordination
        .approval_requests(&*manager, Some(&SpaceSelector::id(&chat.id)))
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);

    // Retrying the request once the chat's agent ended asks the user.
    manager.agents.end_executions(&*manager, &chat.id).await;
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        manager.coordination.notify_approval(&*manager, &routed),
    )
    .await
    .expect("the retry waited on the gate it holds");
    // An ended chat decides nothing more; the user does.
    manager.spaces.chats().await.unwrap();
    let passed = manager
        .coordination
        .approval_request(requested.number)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(passed.decider, None);
    let asked = manager
        .notifications
        .list(false, 10)
        .await
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == AlertKind::ApprovalRequested)
        .count();
    assert_eq!(asked, 1);
}

#[tokio::test]
async fn a_coordinator_approves_only_what_a_grant_covers_and_full_inboxes_reach_the_user() {
    use crate::{
        daemon::{
            approvals::{ApprovalRequest, DecisionStatus, Specification, Target},
            notifications::AlertKind,
        },
        state::AgentState,
    };
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    for workspace in [&parent, &child] {
        manager
            .agents
            .set_agent_state(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                AgentState::Working,
                None,
                None,
            )
            .await
            .unwrap();
    }
    let secret = |workspace: &Workspace, name: &str| {
        ApprovalRequest::new(
            &workspace.id,
            Target::Secret(name.into()),
            "default",
            Specification::Secret(shoal_protocol::approvals::SecretSpecification {
                value: shoal_protocol::config::value::Value::Cmd {
                    cmd: vec!["token-source".into()],
                    on: None,
                },
                tools: vec![],
            }),
            Lifetime::Workspace,
            Some("Publish the package"),
        )
    };
    let user_requests = || async {
        manager
            .notifications
            .list(false, 20)
            .await
            .unwrap()
            .into_iter()
            .filter(|n| n.kind == AlertKind::ApprovalRequested)
            .count()
    };
    for name in ["token", "other"] {
        let grant = manager
            .coordination
            .request_approval(secret(&parent, name))
            .await
            .unwrap()
            .unwrap();
        manager
            .coordination
            .decide_approval(
                &*manager,
                grant.number,
                true,
                None,
                Default::default(),
                None,
            )
            .await
            .unwrap();
    }
    let requested = manager
        .coordination
        .request_approval(secret(&child, "token"))
        .await
        .unwrap()
        .unwrap();
    manager
        .coordination
        .notify_approval(&*manager, &requested)
        .await;
    // The grant ends before the parent decides, so it may no longer approve.
    let parent_id = parent.id.clone();
    manager
        .store
        .write(move |db| {
            shoal_coordination::test_support::remove_requests_for(db, &parent_id, "secret/token")
        })
        .await
        .unwrap();
    assert!(
        manager
            .coordination
            .decide_routed_approval(
                &*manager,
                &Caller::of_space(parent.id.clone()),
                requested.number,
                true,
                None,
                Default::default()
            )
            .await
            .is_err()
    );
    let kept = manager
        .coordination
        .approval_request(requested.number)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (kept.decider.as_ref().map(SpaceId::as_str), kept.status),
        (Some(parent.id.as_str()), DecisionStatus::Pending)
    );

    // A grant for another lifetime does not cover the request, which the
    // parent may still deny.
    let lease = manager
        .coordination
        .request_approval(ApprovalRequest {
            lifetime: Lifetime::Lease,
            ..secret(&parent, "lease")
        })
        .await
        .unwrap()
        .unwrap();
    manager
        .coordination
        .decide_approval(
            &*manager,
            lease.number,
            true,
            None,
            Default::default(),
            None,
        )
        .await
        .unwrap();
    let longer = manager
        .coordination
        .request_approval(secret(&child, "lease"))
        .await
        .unwrap()
        .unwrap();
    manager
        .coordination
        .notify_approval(&*manager, &longer)
        .await;
    assert!(
        manager
            .coordination
            .decide_routed_approval(
                &*manager,
                &Caller::of_space(parent.id.clone()),
                longer.number,
                true,
                None,
                Default::default()
            )
            .await
            .is_err()
    );
    let denied = manager
        .coordination
        .decide_routed_approval(
            &*manager,
            &Caller::of_space(parent.id.clone()),
            longer.number,
            false,
            None,
            Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(denied.status, DecisionStatus::Denied);
    assert_eq!(user_requests().await, 0);

    // A coordinator whose messages are full cannot be told; the user decides.
    let mut n = 0;
    while manager
        .coordination
        .send_space_message(
            &*manager,
            Caller::root(),
            &SpaceSelector::id(&parent.id),
            format!("note {n}"),
            Vec::new(),
        )
        .await
        .is_ok()
    {
        n += 1;
    }
    let other = manager
        .coordination
        .request_approval(secret(&child, "other"))
        .await
        .unwrap()
        .unwrap();
    manager
        .coordination
        .notify_approval(&*manager, &other)
        .await;
    assert_eq!(user_requests().await, 1);
    // It is the user's now, so their inbox lists it.
    let given_back = manager
        .coordination
        .approval_request(other.number)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(given_back.decider, None);
}

#[tokio::test]
async fn routed_decisions_preserve_the_displayed_and_authorized_request() {
    use crate::{
        daemon::approvals::{ApprovalRequest, DecisionStatus, Specification, Target},
        state::AgentState,
    };
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    for workspace in [&parent, &child] {
        manager
            .agents
            .set_agent_state(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                AgentState::Working,
                None,
                None,
            )
            .await
            .unwrap();
    }
    let secret = |workspace: &Workspace| {
        ApprovalRequest::new(
            &workspace.id,
            Target::Secret("token".into()),
            "default",
            Specification::Secret(shoal_protocol::approvals::SecretSpecification {
                value: shoal_protocol::config::value::Value::Cmd {
                    cmd: vec!["token-source".into()],
                    on: None,
                },
                tools: vec![],
            }),
            Lifetime::Workspace,
            Some("Publish the package"),
        )
    };
    let grant = manager
        .coordination
        .request_approval(secret(&parent))
        .await
        .unwrap()
        .unwrap();
    manager
        .coordination
        .decide_approval(
            &*manager,
            grant.number,
            true,
            None,
            Default::default(),
            None,
        )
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
    manager
        .agents
        .executions()
        .issue_scope("scope".into(), caller.clone())
        .await;
    for displayed in [false, true] {
        let requested = manager
            .coordination
            .request_approval(secret(&child))
            .await
            .unwrap()
            .unwrap();
        manager
            .coordination
            .notify_approval(&*manager, &requested)
            .await;
        let shown = manager
            .coordination
            .approval_request(requested.number)
            .await
            .unwrap()
            .unwrap();
        let mut method = ApprovalMethod::DecideApproval {
            number: shown.number.into(),
            approve: true,
            shown: displayed.then(|| Box::new(shown.clone())),
            details: Default::default(),
            env: None,
        };
        if !displayed {
            crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut method)
                .await
                .unwrap();
        }
        let key = shown.key.clone();
        manager
            .store
            .write(move |db| shoal_coordination::test_support::remove_request_by_key(db, &key))
            .await
            .unwrap();
        let replacement = manager
            .coordination
            .request_approval(ApprovalRequest {
                created_at: shown.created_at,
                ..secret(&child)
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(replacement.number, shown.number);
        assert_ne!(replacement.key, shown.key);
        manager
            .coordination
            .notify_approval(&*manager, &replacement)
            .await;
        if displayed {
            crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut method)
                .await
                .unwrap();
        }
        assert!(
            matches!(&method, ApprovalMethod::DecideApproval {shown: Some(bound), ..} if bound.key == shown.key)
        );
        let server = crate::daemon::tests::server(manager.clone());
        let decided = crate::daemon::requests::handle(&server, method.into(), &caller, None).await;
        assert!(decided.is_err(), "a changed request must not be decided");
        assert_eq!(
            manager
                .coordination
                .approval_request(replacement.number)
                .await
                .unwrap()
                .unwrap()
                .status,
            DecisionStatus::Pending
        );
        manager
            .coordination
            .withdraw_approval(&*manager, &SpaceSelector::id(&child.id), replacement.number)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn numbered_requests_can_be_inspected_only_within_the_callers_tree() {
    use crate::daemon::approvals::{ApprovalRequest, Specification, Target};
    let (temp, manager) = manager().await;
    // Threads outside the subtree stay unread where the caller reads only
    // its subtree.
    let reads_its_subtree = "[permissions]\nread_any_space = 'deny'\n";
    crate::daemon::test_support::configure(&manager, reads_its_subtree).await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let other = manager
        .create_workspace(&repo.id, "other".into(), None, None, None)
        .await
        .unwrap();
    manager
        .agents
        .executions()
        .issue_scope(
            "scope".into(),
            Caller {
                space_id: parent.id.clone(),
                execution: None,
                granted: None,
                access: Access::Full,
                vouched: None,
                device: None,
            },
        )
        .await;
    for (workspace, allowed) in [(&parent, true), (&child, true), (&other, false)] {
        let approval = manager
            .coordination
            .request_approval(ApprovalRequest::new(
                &workspace.id,
                Target::Secret("token".into()),
                "default",
                Specification::Secret(shoal_protocol::approvals::SecretSpecification {
                    value: shoal_protocol::config::value::Value::Cmd {
                        cmd: vec!["token-source".into()],
                        on: None,
                    },
                    tools: vec![],
                }),
                Lifetime::Workspace,
                Some("Inspect a request"),
            ))
            .await
            .unwrap()
            .unwrap();
        let thread =
            crate::daemon::test_support::ask(&manager, &workspace.id, "Which database?").await;
        for (number, approval_request) in [(approval.number, true), (thread.number, false)] {
            let read = || -> Operation {
                if approval_request {
                    ApprovalMethod::ShowApproval {
                        number: number.into(),
                    }
                    .into()
                } else {
                    let thread = shoal_protocol::threads::ThreadNumber::Full(number);
                    ThreadMethod::ShowThread { thread }.into()
                }
            };
            let mut method = read();
            let caller =
                crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut method).await;
            // A thread's reader is checked as it is shown.
            if approval_request {
                assert_eq!(caller.is_ok(), allowed);
                if !allowed {
                    continue;
                }
            }
            let caller = caller.unwrap();
            let server = crate::daemon::tests::server(manager.clone());
            let shown = crate::daemon::requests::handle(&server, read(), &caller, None);
            assert_eq!(shown.await.is_ok(), allowed);
            if !allowed {
                continue;
            }
            // Model the number being reassigned to an outside record after authorization.
            let replacement_owner = other.id.clone();
            manager
                .store
                .write(move |db| {
                    if approval_request {
                        shoal_coordination::test_support::give_request(
                            db,
                            number,
                            &replacement_owner,
                        )
                    } else {
                        shoal_coordination::test_support::give_thread(
                            db,
                            number,
                            &replacement_owner,
                        )
                    }
                })
                .await
                .unwrap();
            let shown = crate::daemon::requests::handle(&server, read(), &caller, None).await;
            assert!(
                shown.is_err(),
                "a record of another workspace must not be shown"
            );
            manager
                .store
                .write(move |db| {
                    if approval_request {
                        shoal_coordination::test_support::remove_request(db, number)
                    } else {
                        shoal_coordination::test_support::remove_thread(db, number)
                    }
                })
                .await
                .unwrap();
        }
    }
}

#[tokio::test]
async fn an_agent_holding_its_own_workspace_asks_its_coordinator_which_needs_no_grant() {
    use crate::{
        daemon::{allocation::Allocation, approvals::DecisionStatus},
        model::HoldPlacer,
        protocol::HoldMethod,
        state::AgentState,
    };
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    for workspace in [&parent, &child] {
        manager
            .agents
            .set_agent_state(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                AgentState::Working,
                None,
                None,
            )
            .await
            .unwrap();
        manager
            .agents
            .executions()
            .issue_scope(
                workspace.name.to_string().into(),
                Caller {
                    space_id: workspace.id.clone(),
                    execution: None,
                    granted: None,
                    access: Access::Full,
                    vouched: None,
                    device: None,
                },
            )
            .await;
    }
    let mut acquire = Operation::Hold(HoldMethod::HoldAcquire {
        space: SpaceSelector::id(&child.id),
        name: "review".into(),
        reason: None,
    });
    crate::daemon::scope::authorize(&manager, Some(&"child".into()), &mut acquire)
        .await
        .unwrap();
    let unexplained = manager
        .spaces
        .request_hold(
            &*manager,
            &SpaceSelector::id(&child.id),
            "review".into(),
            None,
        )
        .await;
    assert!(unexplained.is_err(), "a request needs a reason");
    let Allocation::Approval(requested) = manager
        .spaces
        .request_hold(
            &*manager,
            &SpaceSelector::id(&child.id),
            "review".into(),
            Some("Keep my notes".into()),
        )
        .await
        .unwrap()
    else {
        panic!("holding its own workspace needs approval");
    };
    // The parent's agent decides it without a grant of its own.
    let routed = manager
        .coordination
        .approval_request(requested.number)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(routed.decider.as_ref(), Some(&parent.id));
    assert!(
        manager
            .spaces
            .workspace_by_id(&child.id)
            .await
            .unwrap()
            .holds
            .is_empty()
    );
    // A decision stands only with its hold, so a running resource hook,
    // which excludes placing it, refuses the decision.
    let hook = (manager.claims)
        .space_resources([&child.id], crate::daemon::claims::ClaimMode::Exclusive)
        .await
        .unwrap();
    manager
        .coordination
        .decide_routed_approval(
            &*manager,
            &Caller::of_space(parent.id.clone()),
            requested.number,
            true,
            None,
            Default::default(),
        )
        .await
        .unwrap_err();
    let pending = manager
        .coordination
        .approval_request(requested.number)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(pending.status, DecisionStatus::Pending);
    hook.release().await.unwrap();
    let decided = manager
        .coordination
        .decide_routed_approval(
            &*manager,
            &Caller::of_space(parent.id.clone()),
            requested.number,
            true,
            None,
            Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(decided.status, DecisionStatus::Approved);
    // Approval placed the hold, which asking again returns.
    let holds = manager
        .spaces
        .workspace_by_id(&child.id)
        .await
        .unwrap()
        .holds;
    assert_eq!(holds.len(), 1);
    assert_eq!(holds[0].placed_by, HoldPlacer::Agent);
    assert_eq!(holds[0].reason.as_deref(), Some("Keep my notes"));
    let Allocation::Granted(hold) = manager
        .spaces
        .request_hold(
            &*manager,
            &SpaceSelector::id(&child.id),
            "review".into(),
            None,
        )
        .await
        .unwrap()
    else {
        panic!("the approved hold is placed");
    };
    assert_eq!(hold, holds[0]);
    // Asking again makes every acquisition check, such as for a running
    // resource hook.
    let hook = (manager.claims)
        .space_resources([&child.id], crate::daemon::claims::ClaimMode::Exclusive)
        .await
        .unwrap();
    assert!(
        manager
            .spaces
            .request_hold(
                &*manager,
                &SpaceSelector::id(&child.id),
                "review".into(),
                None
            )
            .await
            .is_err()
    );
    hook.release().await.unwrap();
    // Releasing it ends the approval, so holding it again asks again.
    manager
        .spaces
        .release_hold(
            &*manager,
            &SpaceSelector::id(&child.id),
            "review".into(),
            HoldPlacer::Agent,
        )
        .await
        .unwrap();
    assert!(matches!(
        manager
            .spaces
            .request_hold(
                &*manager,
                &SpaceSelector::id(&child.id),
                "review".into(),
                Some("Again".into())
            )
            .await
            .unwrap(),
        Allocation::Approval(_)
    ));

    // Without a coordinator the user decides.
    let Allocation::Approval(requested) = manager
        .spaces
        .request_hold(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "review".into(),
            Some("Keep it".into()),
        )
        .await
        .unwrap()
    else {
        panic!("holding its own workspace needs approval");
    };
    let routed = manager
        .coordination
        .approval_request(requested.number)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(routed.decider, None);
    manager
        .coordination
        .decide_approval(
            &*manager,
            requested.number,
            true,
            None,
            Default::default(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        manager
            .spaces
            .workspace_by_id(&parent.id)
            .await
            .unwrap()
            .holds
            .len(),
        1
    );
}
