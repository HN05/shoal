use crate::daemon::approvals::Undecided;
use crate::daemon::scope::Access;
use crate::{
    daemon::{Manager, scope::Caller},
    state::QueueState,
};
use crate::{
    daemon::{
        agent_service::tests::queue::{add, admitted, create, launch_in, limit_globally, register},
        test_support::manager,
    },
    protocol::QueuedLaunches,
};
use shoal_protocol::space_names::SpaceSelector;

/// The waiting entries' names in queue order.
async fn waiting(manager: &Manager) -> Vec<String> {
    manager
        .agents
        .queue_entries(manager)
        .await
        .unwrap()
        .into_iter()
        .filter(|entry| entry.state == QueueState::Queued)
        .map(|entry| entry.name.into())
        .collect()
}

#[tokio::test]
async fn a_stop_cancels_the_launches_waiting_to_open_its_workspace() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    limit_globally(&manager, 1);
    let first = add(&manager, &repo, "first").await.entry.unwrap();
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
    let launch = manager
        .agents
        .queue_add(&*manager, launch_in(&child, false))
        .await
        .unwrap()
        .entry
        .unwrap();
    let later = add(&manager, &repo, "later").await.entry.unwrap();
    assert_eq!(waiting(&manager).await, ["child", "later"]);

    // `shoal stop --all` stops the workspaces, the starting launch's too;
    // `shoal daemon stop` leaves them.
    let targets = async |launches| {
        manager
            .agents
            .stop_targets(&*manager, launches)
            .await
            .unwrap()
            .into_iter()
            .map(|space| space.id.clone())
            .collect::<Vec<_>>()
    };
    let cancelling = targets(QueuedLaunches::Cancel).await;
    assert_eq!(cancelling.len(), 3, "{cancelling:?}");
    let space_of = |entry: &crate::model::QueueEntry| entry.space_id.clone().unwrap();
    assert!(
        cancelling.contains(&child.id)
            && cancelling.contains(&space_of(&first))
            && cancelling.contains(&space_of(&later)),
        "{cancelling:?}"
    );
    assert!(targets(QueuedLaunches::Keep).await.is_empty());

    let kept = manager
        .agents
        .stop_space_manually(
            &*manager,
            &SpaceSelector::id(&child.id),
            false,
            QueuedLaunches::Keep,
        )
        .await
        .unwrap();
    assert!(kept.cancelled.is_empty());
    assert_eq!(waiting(&manager).await, ["child", "later"]);
    let cancelled = manager
        .agents
        .stop_space_manually(
            &*manager,
            &SpaceSelector::id(&child.id),
            false,
            QueuedLaunches::Cancel,
        )
        .await
        .unwrap();
    let cancelled: Vec<_> = cancelled
        .cancelled
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(cancelled, [launch.id]);
    // The launch in another workspace stays queued.
    assert_eq!(waiting(&manager).await, ["later"]);
}

/// `shoal stop` cancels a launch whose worker is starting its agent, which
/// the queue's spec shows registering after the stop otherwise.
#[tokio::test]
async fn a_stop_cancels_a_starting_launch_before_its_agent_registers() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    limit_globally(&manager, 1);
    let admission = add(&manager, &repo, "first").await;
    assert!(admitted(&admission));
    let launch = admission.entry.unwrap();
    let space = SpaceSelector::id(launch.space_id.as_ref().unwrap());
    let targets = manager
        .agents
        .stop_targets(&*manager, QueuedLaunches::Cancel)
        .await
        .unwrap();
    assert!(
        targets
            .iter()
            .any(|target| launch.space_id.as_ref() == Some(&target.id))
    );

    let stopped = manager
        .agents
        .stop_space_manually(&*manager, &space, false, QueuedLaunches::Cancel)
        .await
        .unwrap();

    let cancelled: Vec<_> = stopped
        .cancelled
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(cancelled, std::slice::from_ref(&launch.id));
    let refused = manager.agents.reserve_queue_entry(&launch.id).await;
    let refusal = format!("{:#}", refused.unwrap_err());
    assert!(refusal.contains("cancelled"), "{refusal}");
}

#[tokio::test]
async fn workspace_processes_see_the_whole_queue_and_act_only_below_theirs() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    limit_globally(&manager, 1);
    add(&manager, &repo, "first").await;
    let parent = create(&manager, &repo, "parent").await;
    let caller = Caller {
        space_id: parent.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let mut children = Vec::new();
    for name in ["one", "two"] {
        let child = manager
            .spaces
            .create_child(
                &*manager,
                &SpaceSelector::id(&parent.id),
                name.into(),
                None,
                Default::default(),
            )
            .await
            .unwrap();
        manager
            .agents
            .queue_add(&*manager, launch_in(&child, false))
            .await
            .unwrap();
        children.push(child);
    }
    let other = add(&manager, &repo, "other").await.entry.unwrap();
    let caller = &caller;

    // Every caller sees every entry, and what holds each waiting one back.
    let visible = manager.coordination.visible_queue(&*manager).await.unwrap();
    let names: Vec<_> = visible
        .iter()
        .map(|entry| (entry.name.as_str(), entry.held_by().cloned()))
        .collect();
    let max_heavy_agents = Some(crate::model::HeldBy::MaxHeavyAgents);
    assert_eq!(
        names,
        [
            ("first", None),
            ("one", max_heavy_agents.clone()),
            ("two", max_heavy_agents.clone()),
            ("other", max_heavy_agents)
        ]
    );
    let reachable = manager
        .coordination
        .reachable_queue(&*manager, caller)
        .await
        .unwrap();
    let names: Vec<_> = reachable.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["one", "two"]);
    manager
        .agents
        .queue_remove(&*manager, &manager.queued("other").await, caller)
        .await
        .unwrap_err();
    manager
        .agents
        .queue_remove(&*manager, &manager.queued("one").await, caller)
        .await
        .unwrap();
    assert_eq!(waiting(&manager).await, ["two", "other"]);

    // A start of an entry beyond its scope is refused before it asks for
    // approval; one within asks.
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
    let start = |entry: String| async {
        let mut method = crate::protocol::QueueMethod::QueueStart {
            entry,
            here: false,
            machine: None,
        };
        crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut method)
            .await
            .unwrap_err()
    };
    let refused = start(manager.queued("other").await).await;
    let refusal = format!("{refused:#}");
    assert!(refusal.contains("outside this space's scope"), "{refusal}");
    let mut run_now = crate::protocol::QueueMethod::AdmitCommand {
        space: SpaceSelector::id(other.space().unwrap()),
        command: shoal_protocol::runs::CommandKey::Named("test".into()),
        configured: None,
        now: true,
        admit_as: Default::default(),
        arrived_at: None,
    };
    let token = "scope".into();
    let refused = crate::daemon::scope::authorize(&manager, Some(&token), &mut run_now);
    let refusal = format!("{:#}", refused.await.unwrap_err());
    assert!(refusal.contains("outside this space's scope"), "{refusal}");
    let requests = manager.coordination.approval_requests(&*manager, None);
    assert_eq!(requests.await.unwrap(), []);
    let asked = start(manager.queued("two").await).await;
    assert!(asked.is::<Undecided>(), "{asked:#}");
}
