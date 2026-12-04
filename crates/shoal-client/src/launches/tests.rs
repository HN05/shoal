use crate::connection::{self};
use crate::test_daemon::{Connect as _, code, queued_plan};
use shoal_daemon::test_daemon::{TestDaemon, fake};
use shoal_protocol::launches::{Launch, SpaceChoice, StartTarget};
use shoal_protocol::model::Workspace;
use shoal_protocol::protocol::LaunchAnswer;
use shoal_protocol::protocol::{
    ErrorCode, WorkspaceMethod,
    operations::{OperationSpec, QueuedLaunch},
};
use shoal_protocol::protocol::{Launched, Started};
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn a_launch_in_a_workspace_queues_its_worker_on_the_launchs_task() {
    let daemon = TestDaemon::start().await;
    shoal_daemon::test_daemon::configure(
        &daemon.manager,
        "[agent]\ndefault = \"probe\"\n[agents.probe]\ncommand = [\"true\"]\n",
    )
    .await;
    let parent = daemon.workspace("parent").await;
    let app = daemon.connector();
    let launch = |workspace: &Workspace, agent: Option<&str>| Launch {
        in_workspace: Some(SpaceChoice::Space(SpaceSelector::id(&workspace.id))),
        agent: agent.map(Into::into),
        task: vec!["Fix the build".into()],
        ..Launch::default()
    };
    let worker = |launched: Launched| match launched.start {
        Started::Worker => launched,
        _ => panic!("expected a worker: {launched:?}"),
    };
    let send = |connector, launch| async move {
        crate::launches::launch(connector, launch)
            .await
            .and_then(LaunchAnswer::launched)
    };
    let queued = worker(send(&app, launch(&parent, Some("probe"))).await.unwrap());
    assert_eq!(queued.space.id, parent.id);
    let entry = queued.entry.unwrap();
    assert_eq!(entry.agent, "probe");
    let plan = queued_plan(&daemon, &entry).await;
    assert_eq!(plan.launch.args, ["Fix the build"]);
    // Without an agent of its own, it queues `agent.default`.
    let other = daemon.workspace("other").await;
    let default = worker(send(&app, launch(&other, None)).await.unwrap());
    assert_eq!(default.entry.unwrap().agent, "probe");

    // A workspace's agent starts the workers of the workspaces below its
    // own only.
    let split = WorkspaceMethod::CreateChild {
        parent: SpaceSelector::id(&parent.id),
        name: "child".into(),
        base: Some("HEAD".into()),
        options: Default::default(),
    };
    let child = connection::request::<Workspace>(&app, split).await.unwrap();
    let agent = daemon.scoped(&parent).await;
    let own = send(&agent, launch(&parent, Some("probe"))).await;
    assert_eq!(code(own), ErrorCode::ScopeDenied);
    let below = worker(send(&agent, launch(&child, Some("probe"))).await.unwrap());
    assert_eq!(below.entry.unwrap().agent, "probe");
}

/// A launch of a new workspace in the test daemon's repository on `branch`.
fn workspace_launch(daemon: &TestDaemon, branch: &str) -> Launch {
    Launch {
        target: Some(StartTarget::Repository(daemon.repository.id.to_string())),
        branch: Some(branch.into()),
        ..Launch::default()
    }
}

#[tokio::test]
async fn a_launch_opens_a_new_workspace_and_prepares_it() {
    let daemon = TestDaemon::start().await;
    shoal_daemon::test_daemon::configure(&daemon.manager, "[agents.probe]\ncommand = [\"true\"]\n")
        .await;
    let app = daemon.connector();
    let launch = Launch {
        agent: Some("probe".into()),
        ..workspace_launch(&daemon, "new")
    };
    let launched = crate::launches::launch(&app, launch)
        .await
        .and_then(LaunchAnswer::launched)
        .unwrap();
    let Started::Preparing { operation, .. } = &launched.start else {
        panic!("expected a workspace: {launched:?}");
    };
    let workspace = launched
        .space
        .to_workspace()
        .expect("the launch made a workspace");
    assert_eq!(workspace.branch().map(|b| b.as_str()), Some("new"));
    let worker = fake::take(operation.as_deref().unwrap());
    // Its agent waits in the queue for the preparation, which queues none.
    let OperationSpec::Prepare { steps, .. } = worker.order.spec.clone() else {
        panic!("expected a preparation: {:?}", worker.order);
    };
    assert!(steps.agent.is_none(), "{steps:?}");
    let entry = launched.entry.expect("the launch queued its agent");
    assert_eq!(entry.agent, "probe");
    assert_eq!(entry.blockers, ["its setup".to_owned()]);
    worker.exit(1);
}

#[tokio::test]
async fn a_launch_that_starts_now_waits_for_none_of_its_blockers() {
    let daemon = TestDaemon::start().await;
    shoal_daemon::test_daemon::configure(&daemon.manager, "[agents.probe]\ncommand = [\"true\"]\n")
        .await;
    let blocker = daemon.workspace("blocker").await;
    let launch = Launch {
        agent: Some("probe".into()),
        blockers: vec![blocker.id.to_string()],
        now: true,
        ..workspace_launch(&daemon, "now")
    };
    let app = daemon.connector();
    let launched = crate::launches::launch(&app, launch)
        .await
        .and_then(LaunchAnswer::launched)
        .unwrap();
    let Started::Preparing { operation, .. } = launched.start else {
        panic!("expected a workspace: {launched:?}");
    };
    fake::take(operation.as_deref().unwrap()).exit(1);
}

#[tokio::test]
async fn a_launch_refuses_what_it_cannot_start_before_it_creates_anything() {
    let daemon = TestDaemon::start().await;
    let app = daemon.connector();
    let refused = [
        (
            Launch {
                agent: Some("missing".into()),
                ..workspace_launch(&daemon, "unknown-agent")
            },
            "\"missing\"",
        ),
        (
            Launch {
                target: Some("https://other.example/team/repo/issues/7".parse().unwrap()),
                ..Launch::default()
            },
            "shoal repo add https://other.example/team/repo",
        ),
        (
            Launch {
                agent: Some("codex".into()),
                blockers: vec!["missing".into()],
                ..workspace_launch(&daemon, "blocked")
            },
            "neither a space nor a queued agent",
        ),
    ];
    for (launch, refusal) in refused {
        let error = crate::launches::launch(&app, launch).await.unwrap_err();
        assert!(format!("{error:#}").contains(refusal), "{error:#}");
    }
    assert!(
        daemon
            .manager
            .spaces
            .list_workspaces()
            .await
            .unwrap()
            .is_empty()
    );
}

/// The launches `daemon` queued in its chats, oldest first.
async fn launched_chats(daemon: &TestDaemon) -> Vec<QueuedLaunch> {
    shoal_daemon::test_daemon::chat_launches(&daemon.manager).await
}

#[tokio::test]
async fn an_app_starts_a_chat_whose_agent_the_daemon_resolves() {
    let daemon = TestDaemon::start().await;
    let app = daemon.connector();
    let start = || Launch {
        target: Some(StartTarget::Repository(
            daemon.repository.path.to_str().unwrap().into(),
        )),
        mode: Some("chat".into()),
        task: vec!["Read the build".into()],
        ..Default::default()
    };
    let error = crate::launches::launch(&app, start()).await.unwrap_err();
    assert!(format!("{error:#}").contains("agent.default"), "{error:#}");
    assert!(launched_chats(&daemon).await.is_empty());
    shoal_daemon::test_daemon::configure(
        &daemon.manager,
        "[agent]\ndefault = \"probe\"\n[agents.probe]\ncommand = [\"true\"]\n",
    )
    .await;
    let started = (crate::launches::launch(&app, start()))
        .await
        .and_then(LaunchAnswer::launched)
        .unwrap();
    let [launched] = launched_chats(&daemon).await.try_into().unwrap();
    assert_eq!(launched.agent, "probe");
    assert_eq!(launched.mode, Some(shoal_protocol::model::chat_mode()));
    assert_eq!(launched.args, ["Read the build"]);
    // It answers with the chat it recorded, whose agent the queue starts.
    assert!(
        matches!(started.start, Started::Queued { .. }),
        "{started:?}"
    );
    let chat = started.space;
    assert!(chat.worktree().is_none(), "the launch started a chat");
    assert_eq!(chat.repository_id(), Some(&daemon.repository.id));
    assert_eq!(chat.parent, None);
    // Without a name of its own, a chat in the checkout takes its
    // repository's and its mode's.
    let named = format!("{} chat", daemon.repository.display_name());
    assert_eq!(chat.name.as_str(), named);
    let chats = daemon.manager.spaces.chats().await.unwrap();
    assert!(chats.iter().any(|recorded| recorded.id == chat.id));
}

#[tokio::test]
async fn a_scoped_app_starts_chats_below_its_own_space() {
    let daemon = TestDaemon::start().await;
    shoal_daemon::test_daemon::configure(&daemon.manager, "[agents.probe]\ncommand = [\"true\"]\n")
        .await;
    let parent = daemon.workspace("parent").await;
    let other = daemon.workspace("other").await;
    let agent = daemon.scoped(&parent).await;
    let parent_id = parent.id.clone();
    let start = |parent: Option<SpaceSelector>| Launch {
        target: Some(StartTarget::Repository(daemon.repository.id.to_string())),
        mode: Some("chat".into()),
        agent: Some("probe".into()),
        parent,
        ..Default::default()
    };
    let launch = |launch| crate::launches::launch(&agent, launch);
    let outside = start(Some(SpaceSelector::id(&other.id)));
    assert!(launch(outside).await.is_err());
    let launched = launch(start(None))
        .await
        .and_then(LaunchAnswer::launched)
        .unwrap();
    // The daemon records it below the caller.
    let parent = launched.space.parent.as_ref().map(|parent| &parent.id);
    assert_eq!(parent, Some(&parent_id));
}
