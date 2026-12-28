//! The checkpoint between proving an agent stopped and letting its wrapper resume.
use super::super::queue;
use super::*;
use crate::daemon::links::wait::test_support::comment_on_watched_pr;
use crate::model::{CheckpointCause, Workspace};
use shoal_core::test_support::git;
use shoal_protocol::executions::Restorer;
use std::fs;

async fn recoverable(manager: &Arc<Manager>, root: &tempfile::TempDir) -> RunningAgent {
    queue::limit_globally(manager, 1);
    let repo = queue::register(manager, root, "repo").await;
    let workspace = queue::create(manager, &repo, "agent").await;
    let mut run = register_agent_in(manager, workspace, true).await;
    run.started(Some(restarts::exited_child().await), Vec::new())
        .await;
    run
}

impl RunningAgent {
    async fn pause_for_restore(&mut self) {
        assert!(matches!(
            read(&mut self.wrapper_side).await,
            Control::OverloadStop { recover: true, .. }
        ));
        let paused = ExecutionEvent::Paused {
            memory: None,
            ended: None,
            closed: false,
            environment: Default::default(),
        };
        assert_eq!(self.pause(&paused).await, Restorer::Wrapper);
    }

    async fn sleep_until_linked(&mut self, manager: &Manager) -> Result<()> {
        manager
            .agents
            .set_agent_state(
                manager,
                &SpaceSelector::id(&self.workspace.id),
                crate::state::AgentState::Idle,
                Some(self.execution.clone()),
                None,
            )
            .await?;
        let later = crate::time::UnixTime::now() + std::time::Duration::from_secs(60);
        manager.agents.stop_idle_agents(manager, later).await?;
        self.pause_for_restore().await;
        let queue = manager.agents.agent_queue();
        guard("the wrapper's restore link", async {
            while !queue.restore_links().contains(&self.execution) {
                queue.woken().await;
            }
        })
        .await;
        let state = manager.store.state();
        assert!(shoal_store::agent_queue::of_execution(&state, &self.execution).is_some());
        Ok(())
    }

    async fn wake_for_update(&mut self, manager: &Manager) -> Result<()> {
        comment_on_watched_pr(manager, &self.workspace.id).await;
        manager.agents.dispatch_queue(manager).await?;
        self.resume().await;
        let links = manager.agents.agent_queue().restore_links();
        assert!(!links.contains(&self.execution), "{links:?}");
        Ok(())
    }

    async fn resume(&mut self) {
        assert!(matches!(
            read(&mut self.wrapper_side).await,
            Control::Resume { .. }
        ));
        self.started(
            Some(restarts::exited_child().await),
            vec![self.execution.clone()],
        )
        .await;
    }
}

async fn assert_saved(manager: &Manager, workspace: &Workspace, contents: &str) -> Result<()> {
    let space = SpaceSelector::id(&workspace.id);
    let saved = manager.spaces.checkpoints(&space, None).await?.unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].cause, CheckpointCause::AgentStopped);
    let file = format!("{}:scratch", saved[0].commit);
    assert_eq!(git(&workspace.path, &["show", &file]), contents);
    Ok(())
}

#[tokio::test]
async fn a_stalled_git_gate_does_not_strand_an_idle_wrappers_restore() -> Result<()> {
    let (root, manager) = manager().await;
    let mut run = recoverable(&manager, &root).await;
    let workspace = run.workspace.clone();
    let space = SpaceSelector::id(&workspace.id);
    let scratch = workspace.path.join("scratch");
    fs::write(&scratch, "pending edits")?;
    let log = root.path().join("checkpoint.log");
    let _capture = shoal_daemon_base::log::capture(fs::File::create(&log)?);
    let held = manager.gates.lock_git(workspace.repository_id()).await;
    run.sleep_until_linked(&manager).await?;
    run.wake_for_update(&manager).await?;

    let recorded = fs::read_to_string(log)?;
    let name = &workspace.name;
    let skipped = format!("skipping checkpoint of {name} before resume: Git gate");
    assert!(recorded.contains(&skipped), "{recorded}");
    let saved = manager.spaces.checkpoints(&space, None).await?.unwrap();
    assert!(saved.is_empty(), "{saved:?}");
    assert_eq!(fs::read_to_string(&scratch)?, "pending edits");

    // The next ordinary exit still waits for Git and saves the resumed agent's work.
    fs::write(scratch, "after resume")?;
    let gate = manager.gates.git_gate(workspace.repository_id());
    let owners = Arc::strong_count(&gate);
    let release = async {
        guard("the exit checkpoint waiting for Git", async {
            while Arc::strong_count(&gate) == owners {
                tokio::task::yield_now().await;
            }
        })
        .await;
        drop(held);
    };
    tokio::join!(run.finish(&manager), release);
    assert_saved(&manager, &workspace, "after resume").await
}

#[tokio::test]
async fn an_idle_stop_saves_the_edits_before_restore_admission() -> Result<()> {
    let (root, manager) = manager().await;
    let mut run = recoverable(&manager, &root).await;
    fs::write(run.workspace.path.join("scratch"), "before resume")?;
    run.sleep_until_linked(&manager).await?;
    assert_saved(&manager, &run.workspace, "before resume").await?;
    run.wake_for_update(&manager).await?;
    run.finish(&manager).await;
    Ok(())
}

#[tokio::test]
async fn a_busy_git_gate_allows_an_explicit_restart_in_place() -> Result<()> {
    let (root, manager) = manager().await;
    let mut run = recoverable(&manager, &root).await;
    let held = manager.gates.lock_git(run.workspace.repository_id()).await;
    let id = run.execution.clone();
    let restart = manager.agents.restart_agent(&*manager, &id, true, None);
    let wrapper = async {
        run.pause_for_restore().await;
        run.resume().await;
    };
    let (result, ()) = tokio::join!(guard("the agent's restart", restart), wrapper);
    result?;
    drop(held);
    run.finish(&manager).await;
    Ok(())
}
