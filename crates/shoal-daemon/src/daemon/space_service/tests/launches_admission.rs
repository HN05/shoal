use crate::daemon::Manager;
use crate::daemon::scope::Caller;
use crate::daemon::test_support::{global_config, manager, repository};
use crate::model::Repository;
use shoal_protocol::launches::{Launch, LaunchSource, StartTarget};
use std::sync::Arc;

/// A registered repository on a machine that admits no heavy agent.
async fn machine_without_heavy_agents(manager: &Manager, temp: &tempfile::TempDir) -> Repository {
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 0\n[machine.overload.disk]\nenabled = false\n\
         [agents.profiles.claude]\ncommand = ['sh']\n",
    ));
    let path = repository(temp.path(), "repo");
    let path = path.to_str().unwrap().into();
    (manager.repositories.register(path, None, None))
        .await
        .unwrap()
}

/// The start of an agent in `mode` in `repo`, named `name`.
fn start(repo: &Repository, mode: &str, name: &str) -> Launch {
    Launch {
        target: Some(StartTarget::Repository(repo.id.to_string())),
        mode: Some(mode.into()),
        name: Some(name.into()),
        agent: Some("claude".into()),
        ..Launch::default()
    }
}

async fn launch(manager: &Arc<Manager>, launch: Launch) -> anyhow::Result<()> {
    let daemon = manager.daemon();
    let launched = (manager.spaces).launch(&daemon, launch, LaunchSource::Manual, Caller::root());
    launched.await.map(drop)
}

/// A heavy agent that would wait for good is refused before anything is
/// recorded, while a light one starts.
#[tokio::test]
async fn a_machine_without_heavy_agents_refuses_only_a_heavy_start() {
    let (temp, manager) = manager().await;
    let repo = machine_without_heavy_agents(&manager, &temp).await;

    let heavy = launch(&manager, start(&repo, "worker", "fix")).await;

    let refused = format!("{:#}", heavy.unwrap_err());
    assert!(refused.contains("max_heavy_agents"), "{refused}");
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());
    launch(&manager, start(&repo, "chat", "talk"))
        .await
        .unwrap();
}

/// A mode that starts a space without a repository is weighed in the global
/// config, as the queue weighs it, even when it starts from a repository
/// whose config makes it heavy.
#[tokio::test]
async fn a_chat_without_a_repository_is_weighed_by_the_global_config() {
    let (temp, manager) = manager().await;
    let repo = machine_without_heavy_agents(&manager, &temp).await;
    let heavy = "[modes.orchestrate]\nweight = \"heavy\"\n";
    (manager.write_local_config(&repo.id, Some(heavy.into())))
        .await
        .unwrap();
    let from_repository = Launch {
        mode: Some("orchestrate".into()),
        name: Some("lead".into()),
        agent: Some("claude".into()),
        directory: Some(repo.path.clone()),
        ..Launch::default()
    };

    launch(&manager, from_repository).await.unwrap();
}
