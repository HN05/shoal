use crate::{daemon::Manager, state::BlockerKind};
use crate::{
    daemon::{
        agent_service::tests::queue::{admitted, create, register, request, started},
        test_support::{commit, global_config, manager},
        workspace_files::Attacher,
    },
    model::{QueueEntry, QueueRequest, Repository},
    removal::{InspectionPolicy, UnsavedWork},
};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::assignments::Done;
use shoal_protocol::progress::Blocker;
use shoal_protocol::space_names::SpaceSelector;

/// Queue `name` blocked by `blockers` in a repository without agent limits.
async fn add_blocked(
    manager: &Manager,
    repository: &Repository,
    name: &str,
    blockers: Vec<Blocker>,
) -> QueueEntry {
    let admission = manager
        .agents
        .queue_add(
            manager,
            QueueRequest {
                blockers,
                ..request(manager, repository, name, false).await
            },
        )
        .await
        .unwrap();
    assert!(!admitted(&admission), "{name} waits for its blockers");
    admission.entry.unwrap()
}

async fn entry(manager: &Manager, id: &QueueEntryId) -> QueueEntry {
    manager
        .agents
        .queue_entries(manager)
        .await
        .unwrap()
        .into_iter()
        .find(|entry| &entry.id == id)
        .unwrap()
}

async fn space(manager: &Manager, name: &str) -> Blocker {
    Blocker::Space(manager.queued(name).await)
}

#[tokio::test]
async fn launches_start_once_a_blocker_is_done_at_its_head() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [machine.overload.memory]\nenabled = false",
    ));
    let api = create(&manager, &repo, "api").await;
    // Without a limit a launch that waits for other work still queues.
    let ui = add_blocked(&manager, &repo, "ui", vec![space(&manager, "api").await]).await;
    assert_eq!(ui.blockers, [format!("api ({})", api.id)]);

    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&api.id),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    std::fs::write(api.path.join("more"), "more\n").unwrap();
    commit(&api.path, "more");
    // A commit after completion is work in progress again.
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(!started(&ui.id));
    assert_eq!(
        entry(&manager, &ui.id).await.blockers,
        [format!("api ({})", api.id)]
    );

    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&api.id),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(started(&ui.id));
    assert!(entry(&manager, &ui.id).await.blockers.is_empty());
}

#[tokio::test]
async fn only_a_completed_chat_releases_a_launch() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [machine.overload.memory]\nenabled = false",
    ));
    let notes =
        crate::daemon::test_support::chat(&manager, "notes", "chat", Some(&repo), None).await;
    let blocker = Blocker::Space(notes.id.to_string());
    let ui = add_blocked(&manager, &repo, "ui", vec![blocker]).await;
    assert_eq!(ui.blockers, [format!("notes ({})", notes.id)]);

    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&notes.id),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(started(&ui.id));

    let talk = crate::daemon::test_support::chat(&manager, "talk", "chat", Some(&repo), None).await;
    let blocker = Blocker::Space(talk.id.to_string());
    let docs = add_blocked(&manager, &repo, "docs", vec![blocker]).await;
    manager.agents.end_executions(&*manager, &talk.id).await;
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&talk.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(!started(&docs.id));
    let selector = SpaceSelector::id(&talk.id);
    manager
        .spaces
        .restore_space(
            &*manager,
            &selector,
            None,
            crate::daemon::scope::Caller::root(),
        )
        .await
        .unwrap();
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(!started(&docs.id));
    manager
        .spaces
        .mark_space_done(&*manager, &selector, Done::default(), &Attacher::User)
        .await
        .unwrap();
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(started(&docs.id));
}

#[tokio::test]
async fn issue_blockers_wait_for_closure_or_a_done_workspace_linking_them() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [machine.overload.memory]\nenabled = false",
    ));
    let (closed, linked) = (
        "https://forge.example/team/repo/issues/1",
        "https://forge.example/team/repo/issues/2",
    );
    let blockers = vec![
        Blocker::Issue(closed.parse().unwrap()),
        Blocker::Issue(linked.parse().unwrap()),
    ];
    let launch = add_blocked(&manager, &repo, "launch", blockers).await;
    assert_eq!(launch.blockers, [closed, linked]);

    let cleared = shoal_daemon_base::blockers::Lookup::Cleared("it closed".into());
    let lookups = [((BlockerKind::Issue, closed.to_owned()), cleared)].into();
    manager
        .agents
        .forget_cleared_launch_blockers(&lookups)
        .await
        .unwrap();
    // Several workspaces may link the issue; any one done completes it.
    let fix = create(&manager, &repo, "fix").await;
    let pending = create(&manager, &repo, "pending").await;
    for workspace in [&fix, &pending] {
        let (id, url) = (workspace.id.clone(), linked.to_owned());
        manager
            .store
            .write(move |db| {
                shoal_links::issue::details::link(db, &id, &url);
                Ok(())
            })
            .await
            .unwrap();
    }
    assert_eq!(
        entry(&manager, &launch.id).await.blockers,
        [format!("fix or pending ({linked})")]
    );
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&fix.id),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(started(&launch.id));
}

#[tokio::test]
async fn done_blockers_on_separate_branches_let_a_launch_start() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [machine.overload.memory]\nenabled = false",
    ));
    let (lower, separate) = (
        create(&manager, &repo, "lower").await,
        create(&manager, &repo, "separate").await,
    );
    for workspace in [&lower, &separate] {
        std::fs::write(workspace.path.join(&workspace.name), "work\n").unwrap();
        commit(&workspace.path, &workspace.name);
    }
    let apart = add_blocked(
        &manager,
        &repo,
        "apart",
        vec![
            space(&manager, "lower").await,
            space(&manager, "separate").await,
        ],
    )
    .await;
    for workspace in [&lower, &separate] {
        manager
            .spaces
            .mark_space_done(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                Done::default(),
                &Attacher::User,
            )
            .await
            .unwrap();
    }
    // A blocker only holds the launch, which builds on none of them.
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(started(&apart.id));
}
