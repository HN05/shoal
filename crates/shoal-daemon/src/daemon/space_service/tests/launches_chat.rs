use crate::daemon::Manager;
use crate::daemon::scope::Caller;
use shoal_protocol::launches::ItemChoice;
use shoal_protocol::launches::Launch;
use shoal_protocol::protocol::LaunchAnswer;

use crate::daemon::test_support::{global_config, manager, repository};
use shoal_protocol::launches::{LaunchSource, StartTarget};

/// A launch that starts a chat records it and queues its agent with the
/// prompt, which the queue's start gives the agent as its first message.
#[tokio::test]
async fn a_chat_launch_queues_its_agent_with_its_prompt() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    manager.publish_config(global_config(
        "[agents.profiles.claude]\ncommand = ['sh']\n",
    ));
    let launch = Launch {
        target: Some(StartTarget::Repository(repo.id.to_string())),
        mode: Some("chat".into()),
        name: Some("prompted talk".into()),
        agent: Some("claude".into()),
        prompt: Some("Set up the repository".into()),
        ..Launch::default()
    };

    let launched = (manager.spaces.launch(
        &manager.daemon(),
        launch,
        LaunchSource::Manual,
        Caller::root(),
    ))
    .await
    .and_then(LaunchAnswer::launched)
    .unwrap();

    assert!(launched.space.worktree().is_none());
    let entry = launched.entry.unwrap();
    assert_eq!(entry.space(), Some(&launched.space.id));
    let start = manager.agents.queued_plan(&entry.id).await.unwrap().start;
    assert_eq!(
        start.launch.prompt.as_deref(),
        Some("Set up the repository")
    );
    let started = crate::daemon::queued_starts::fake::STARTED
        .lock()
        .unwrap()
        .clone();
    assert!(started.iter().any(|(id, _)| *id == entry.id));
}

/// A chat whose agent its caller runs here is recorded with its agent's
/// entry starting for that caller, which the queue does not start in a
/// place of its own.
#[tokio::test]
async fn a_chat_run_here_leaves_its_starting_agent_to_its_caller() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    manager.publish_config(global_config(
        "[agents.profiles.claude]\ncommand = ['sh']\n",
    ));
    let launch = Launch {
        target: Some(StartTarget::Repository(repo.id.to_string())),
        mode: Some("chat".into()),
        name: Some("talk here".into()),
        agent: Some("claude".into()),
        here: true,
        ..Launch::default()
    };

    let launched = (manager.spaces.launch(
        &manager.daemon(),
        launch,
        LaunchSource::Manual,
        Caller::root(),
    ))
    .await
    .and_then(LaunchAnswer::launched)
    .unwrap();

    assert!(launched.space.worktree().is_none());
    let entry = launched.entry.unwrap();
    assert_eq!(entry.space(), Some(&launched.space.id));
    assert_eq!(entry.state, crate::state::QueueState::Starting);
    let started = crate::daemon::queued_starts::fake::STARTED
        .lock()
        .unwrap()
        .clone();
    assert!(!started.iter().any(|(id, _)| *id == entry.id));
}

/// A registered repository whose remote is a forge's, which Shoal never
/// reaches, and agents and modes that start chats with and without one.
pub(super) async fn offline_machine(
    manager: &Manager,
    temp: &tempfile::TempDir,
) -> crate::model::Repository {
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [modes.solo]\nworktree = false\nrepository = false\n\
         [agents.profiles.claude]\ncommand = ['sh']\n",
    ));
    let path = repository(temp.path(), "repo");
    crate::daemon::test_support::git(&path, &["config", "protocol.allow", "never"]);
    let remote = ["remote", "add", "origin", "https://github.com/team/repo"];
    crate::daemon::test_support::git(&path, &remote);
    let path = path.to_str().unwrap().into();
    manager
        .repositories
        .register(path, None, None)
        .await
        .unwrap()
}

/// A chat a launch names on an issue it names by number, which it cannot
/// read, is recorded linked to that issue before its agent starts, and the
/// answer names the chat as recorded with its agent's entry.
#[tokio::test]
async fn a_launched_chat_is_recorded_with_its_issue_before_its_agent_starts() {
    let (temp, manager) = manager().await;
    let repo = offline_machine(&manager, &temp).await;
    let launch = Launch {
        target: Some(StartTarget::Repository(repo.id.to_string())),
        mode: Some("chat".into()),
        name: Some("planning".into()),
        agent: Some("claude".into()),
        issue: Some(ItemChoice::Named("316".parse().unwrap())),
        ..Launch::default()
    };

    let launched = manager
        .spaces
        .launch(
            &manager.daemon(),
            launch,
            LaunchSource::Manual,
            Caller::root(),
        )
        .await
        .and_then(LaunchAnswer::launched)
        .unwrap();

    let chats = manager.spaces.chats().await.unwrap();
    let chat = chats.iter().find(|chat| chat.name == "planning").unwrap();
    assert!(chat.links.issues.is_empty());
    let linked: Vec<_> = (chat.links.related.iter())
        .map(|issue| issue.url.url())
        .collect();
    assert_eq!(linked, ["https://github.com/team/repo/issues/316"]);
    assert_eq!(launched.space.id, chat.id);
    assert_eq!(launched.space.links, chat.links);
    let entry = launched.entry.unwrap();
    assert_eq!(entry.space(), Some(&chat.id));
    // Its agent starts on the issue its link resolved, which its start
    // reads again.
    let start = manager.agents.queued_plan(&entry.id).await.unwrap().start;
    let issue = start.launch.issue.map(|issue| issue.url.url().to_owned());
    assert_eq!(
        issue.as_deref(),
        Some("https://github.com/team/repo/issues/316")
    );
}

/// A chat without a repository that starts on nothing links nothing and
/// warns of nothing.
#[tokio::test]
async fn a_chat_without_a_repository_links_nothing_and_warns_of_nothing() {
    let (temp, manager) = manager().await;
    offline_machine(&manager, &temp).await;
    let launch = Launch {
        mode: Some("solo".into()),
        name: Some("orchestrating".into()),
        agent: Some("claude".into()),
        ..Launch::default()
    };

    let launched = manager
        .spaces
        .launch(
            &manager.daemon(),
            launch,
            LaunchSource::Manual,
            Caller::root(),
        )
        .await
        .and_then(LaunchAnswer::launched)
        .unwrap();

    assert!(launched.warnings.is_empty(), "{:?}", launched.warnings);
    assert_eq!(launched.space.repository_id().cloned(), None);
    let chats = manager.spaces.chats().await.unwrap();
    let chat = (chats.iter())
        .find(|chat| chat.name == "orchestrating")
        .unwrap();
    assert!(chat.links.is_empty());
}

/// A chat a launch names on an issue whose repository has no forge to
/// resolve it, which nothing could read later either, is refused before
/// anything is recorded, rather than starting without its issue.
#[tokio::test]
async fn a_chat_on_an_issue_nothing_can_resolve_is_refused() {
    let (temp, manager) = manager().await;
    manager.publish_config(global_config(
        "[agents.profiles.claude]\ncommand = ['sh']\n",
    ));
    let checkout = repository(temp.path(), "repo");
    let path = checkout.to_str().unwrap().into();
    let repo = manager
        .repositories
        .register(path, None, None)
        .await
        .unwrap();
    let launch = Launch {
        target: Some(StartTarget::Repository(repo.id.to_string())),
        mode: Some("chat".into()),
        name: Some("planning".into()),
        agent: Some("claude".into()),
        issue: Some(ItemChoice::Named("316".parse().unwrap())),
        ..Launch::default()
    };

    let refused = manager
        .spaces
        .launch(
            &manager.daemon(),
            launch,
            LaunchSource::Manual,
            Caller::root(),
        )
        .await
        .and_then(LaunchAnswer::launched);

    assert!(refused.is_err());
    assert!(manager.spaces.chats().await.unwrap().is_empty());
    assert!(
        manager
            .agents
            .queue_entries(&*manager,)
            .await
            .unwrap()
            .is_empty()
    );
}
