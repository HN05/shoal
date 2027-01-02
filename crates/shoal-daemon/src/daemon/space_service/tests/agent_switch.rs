use crate::daemon::scope::Caller;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{
    config::modes::ModeName,
    daemon::{
        Manager,
        test_support::{global_config, manager, repository},
    },
    execution::recovery::LastSession,
    model::Workspace,
    protocol::AgentChange,
    state::AgentState,
};
use shoal_core::test_support::stalls::guard;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::files::FileSource;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::test_support::refusals::Refusal;

/// Agents the test machine has: `sh` stands in for each tool.
const TOOLS: &str =
    "[agents.profiles.claude]\ncommand = ['sh']\n[agents.profiles.codex]\ncommand = ['sh']\n";

/// A change to `agent` with `note`.
fn to(agent: &str, note: Option<&str>) -> AgentChange {
    AgentChange {
        agent: Some(agent.into()),
        note: note.map(str::to_owned),
        ..Default::default()
    }
}

/// A registered repository whose agents keep Claude's config in `claude`
/// under `root`, where its sessions' files are.
async fn repository_with_sessions(root: &Path, manager: &Manager) -> crate::model::Repository {
    let path = repository(root, "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let claude = root.join("claude").to_string_lossy().into_owned();
    let environment = [("CLAUDE_CONFIG_DIR".to_owned(), claude)].into();
    (manager.agents)
        .keep_repository_agent_environment(manager, &repo.id, environment)
        .await
        .unwrap();
    repo
}

/// Write Claude's transcript of `session` under `root`, `contents` long,
/// and return its path.
fn transcript(root: &Path, session: &str, contents: &str) -> PathBuf {
    let path = root.join(format!("claude/projects/repo/{session}.jsonl"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, contents).unwrap();
    path
}

/// A workspace whose Claude agent exited, keeping session `s1`.
async fn stopped_workspace(root: &Path, manager: &Arc<Manager>) -> Workspace {
    let repo = repository_with_sessions(root, manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    let exited = LastSession {
        execution: ExecutionId::generate(),
        agent: "claude".into(),
        session: Some("s1".into()),
        moved: false,
        copied: None,
        converted: false,
        handoff: None,
        restart: None,
        origin: None,
        stop: None,
        turn: None,
        model: Default::default(),
        mode: ModeName::DEFAULT,
        narrowing: Default::default(),
    };
    (manager
        .agents
        .save_last_session(&**manager, &workspace.id, exited))
    .await
    .unwrap();
    workspace
}

/// The space's last session, which a handoff leaves as its only one.
async fn only_last_session(manager: &Manager, id: &SpaceId) -> LastSession {
    let sessions = crate::daemon::test_support::last_sessions(manager, id).await;
    let [last] = sessions.as_slice() else {
        panic!("one last session: {sessions:?}");
    };
    last.clone()
}

async fn relocate(manager: &Arc<Manager>) {
    (manager.spaces)
        .relocate_finished_turns(&**manager)
        .await
        .unwrap();
}

/// Whether a restore of the agent of the space `id` is queued.
async fn restore_queued(manager: &Manager, id: &SpaceId) -> bool {
    let entries = manager.agents.queue_entries(manager).await.unwrap();
    (entries.iter()).any(|entry| entry.space_id.as_ref() == Some(id))
}

#[tokio::test]
async fn a_switch_to_the_tool_the_space_runs_is_refused() {
    let (root, manager) = manager().await;
    manager.publish_config(global_config(TOOLS));
    let workspace = stopped_workspace(root.path(), &manager).await;
    let selector = SpaceSelector::id(&workspace.id);

    let refused = (manager.spaces)
        .convert(
            &*manager,
            &selector,
            None,
            to("claude", None),
            Caller::root(),
        )
        .await
        .unwrap_err();

    assert!(format!("{refused:#}").contains("already"), "{refused:#}");
    let last = only_last_session(&manager, &workspace.id).await;
    assert_eq!(last.session.as_ref().map(|s| s.as_str()), Some("s1"));
    assert!(!restore_queued(&manager, &workspace.id).await);
}

/// A switch that cannot save the agent taking over discards nothing, as
/// it saves it in the transaction that discards the agent leaving, so the
/// space keeps that one to resume and the switch is over.
#[tokio::test]
async fn a_switch_that_cannot_save_the_new_agent_keeps_the_old_one() {
    let (root, manager) = manager().await;
    manager.publish_config(global_config(TOOLS));
    let workspace = stopped_workspace(root.path(), &manager).await;
    // The store refuses the new agent's record, as it does once the disk is
    // full.
    Refusal::of(&["saved_work"], "database or disk is full")
        .impose_in(&manager.store)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);

    let switching = (manager.spaces).convert(
        &*manager,
        &selector,
        None,
        to("codex", None),
        Caller::root(),
    );
    switching.await.unwrap();
    relocate(&manager).await;

    assert!(!manager.spaces.converting(&workspace.id).await.unwrap());

    let last = only_last_session(&manager, &workspace.id).await;
    assert_eq!(
        (last.agent.name(), last.session.as_ref().map(|s| s.as_str())),
        ("claude", Some("s1"))
    );
    assert!(!restore_queued(&manager, &workspace.id).await);
}

/// A change to the same agent, going on with `note`.
fn noted(note: &str) -> AgentChange {
    AgentChange {
        note: Some(note.into()),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_mode_changes_once_the_turn_ends_in_a_fork_of_the_session() {
    let (root, manager) = manager().await;
    manager.publish_config(global_config(TOOLS));
    let repo = repository_with_sessions(root.path(), &manager).await;
    let talk = crate::daemon::test_support::chat(&manager, "talk", "chat", Some(&repo), None).await;
    let mut process = crate::daemon::test_support::agent_process(&manager, &talk.id).await;
    crate::daemon::test_support::report_session(&manager, &talk.id, "s1").await;
    let selector = SpaceSelector::id(&talk.id);
    let state = |state| (manager.agents).set_agent_state(&*manager, &selector, state, None, None);
    state(AgentState::Working).await.unwrap();

    let switched = (manager.spaces)
        .convert(
            &*manager,
            &selector,
            Some(ModeName::DEFAULT),
            noted("Fix the test"),
            Caller::root(),
        )
        .await
        .unwrap();
    assert!(switched.after_turn);
    assert_eq!(switched.from.as_ref(), Some(&switched.to));
    relocate(&manager).await;
    assert!(manager.spaces.converting(&talk.id).await.unwrap());
    state(AgentState::Idle).await.unwrap();
    relocate(&manager).await;

    process.wait().unwrap();
    assert!(!manager.spaces.converting(&talk.id).await.unwrap());
    let last = only_last_session(&manager, &talk.id).await;
    assert_eq!(last.session.as_ref().map(|s| s.as_str()), Some("s1"));
    assert!(last.converted, "the session forks");
    assert_eq!(last.mode, ModeName::DEFAULT);
    let brief = last.handoff.expect("what the agent is told");
    assert!(brief.told.contains("worker mode"), "{}", brief.told);
    assert_eq!(brief.note.as_deref(), Some("Fix the test"));
    // No session goes to another tool, and the mode opens no worktree.
    let files = manager.spaces.attached_files(&selector).await.unwrap();
    assert!(files.is_empty(), "{files:?}");
    let space = manager.spaces.space(&selector).await.unwrap();
    assert_eq!(space.mode, Some(ModeName::DEFAULT));
    assert!(space.worktree().is_none());
    assert!(restore_queued(&manager, &talk.id).await);
}

#[tokio::test]
async fn a_mode_without_a_worktree_leaves_a_stopped_agent_s_and_its_model() {
    let (root, manager) = manager().await;
    manager.publish_config(global_config(TOOLS));
    let workspace = stopped_workspace(root.path(), &manager).await;
    let mut stopped = only_last_session(&manager, &workspace.id).await;
    stopped.model.model = Some("opus".into());
    (manager.agents)
        .save_last_session(&*manager, &workspace.id, stopped)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);

    let switched = (manager.spaces)
        .convert(
            &*manager,
            &selector,
            Some(ModeName::CHAT),
            AgentChange::default(),
            Caller::root(),
        )
        .await
        .unwrap();
    assert!(!switched.after_turn);
    relocate(&manager).await;

    let last = only_last_session(&manager, &workspace.id).await;
    assert_eq!(last.mode, ModeName::CHAT);
    assert_eq!(last.model.model.as_deref(), Some("opus"));
    let space = manager.spaces.space(&selector).await.unwrap();
    assert_eq!(space.mode, Some(ModeName::CHAT));
    assert!(space.worktree().is_some());
    assert!(restore_queued(&manager, &workspace.id).await);
}

/// The space's agent becomes Codex, which did not start since.
async fn hand_over_to_codex(manager: &Manager, id: &SpaceId) {
    let waiting = LastSession {
        agent: "codex".into(),
        session: None,
        handoff: Some(crate::execution::recovery::HandoffBrief {
            told: "The sessions are in the attached files.".into(),
            note: Some("Fix the test".into()),
        }),
        ..only_last_session(manager, id).await
    };
    (manager.agents)
        .save_last_session(manager, id, waiting)
        .await
        .unwrap();
}

/// A tool that takes work over has no session until it starts, so what it is
/// to be told is all it has of the work.
#[tokio::test]
async fn a_mode_change_keeps_a_handoff_the_new_tool_was_not_told_yet() {
    let (root, manager) = manager().await;
    manager.publish_config(global_config(TOOLS));
    let workspace = stopped_workspace(root.path(), &manager).await;
    hand_over_to_codex(&manager, &workspace.id).await;
    let selector = SpaceSelector::id(&workspace.id);

    (manager.spaces)
        .convert(
            &*manager,
            &selector,
            Some(ModeName::CHAT),
            noted("Then plan"),
            Caller::root(),
        )
        .await
        .unwrap();
    relocate(&manager).await;

    let last = only_last_session(&manager, &workspace.id).await;
    assert_eq!(last.mode, ModeName::CHAT);
    assert_eq!(last.session, None);
    assert!(!last.converted, "it has no session to fork");
    let brief = last.handoff.expect("what the agent is told");
    assert!(brief.told.contains("attached files"), "{}", brief.told);
    assert!(brief.told.contains("chat mode"), "{}", brief.told);
    assert_eq!(brief.note.as_deref(), Some("Fix the test\n\nThen plan"));
}

#[tokio::test]
async fn a_mode_change_keeps_what_an_agent_stopped_as_it_started_was_not_told() {
    let (root, manager) = manager().await;
    manager.publish_config(global_config(TOOLS));
    let workspace = stopped_workspace(root.path(), &manager).await;
    let stopped = serde_json::json!({
        "agent": "claude", "stage": "stopped", "session": "s1", "converted": true,
        "handoff": {"told": "Now a planner.", "note": "Fix the test"},
        "model": "opus", "mode": "plan",
    });
    let stopped = serde_json::from_value(stopped).unwrap();
    (manager.agents)
        .seed_saved_record(
            &*manager,
            &workspace.id,
            &ExecutionId::generate(),
            stopped,
            None,
        )
        .await
        .unwrap();

    (manager.spaces)
        .convert(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Some(ModeName::CHAT),
            noted("Then talk"),
            Caller::root(),
        )
        .await
        .unwrap();
    relocate(&manager).await;

    let sessions = crate::daemon::test_support::last_sessions(&manager, &workspace.id).await;
    let mut changed = (sessions.into_iter()).filter(|last| last.mode == ModeName::CHAT);
    let last = changed.next().expect("the agent in its new mode");
    assert_eq!((last.converted, last.session), (true, Some("s1".into())));
    assert_eq!(last.model.model.as_deref(), Some("opus"));
    let brief = last.handoff.expect("what the agent is told");
    assert!(
        brief.told.starts_with("Now a planner.") && brief.told.contains("chat mode"),
        "{}",
        brief.told
    );
    assert_eq!(brief.note.as_deref(), Some("Fix the test\n\nThen talk"));
}

#[tokio::test]
async fn a_move_keeps_a_handoff_the_new_tool_was_not_told_yet() {
    let (root, manager) = manager().await;
    manager.publish_config(global_config(TOOLS));
    let workspace = stopped_workspace(root.path(), &manager).await;
    hand_over_to_codex(&manager, &workspace.id).await;
    let waiting = only_last_session(&manager, &workspace.id).await;

    let worktree = &workspace.repository.worktree.id;
    (manager.spaces)
        .release_worktree(&*manager, &workspace.id, worktree)
        .await
        .unwrap();

    let space = (manager.spaces)
        .space(&SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert!(space.worktree().is_none(), "it left its worktree");
    let last = only_last_session(&manager, &workspace.id).await;
    assert!(!last.converted, "it has no session to fork");
    assert_eq!(last.handoff, waiting.handoff);
}

#[tokio::test]
async fn a_permission_narrowed_while_a_mode_change_waits_stays_narrowed() {
    let (root, manager) = manager().await;
    manager.publish_config(global_config(TOOLS));
    let repo = repository_with_sessions(root.path(), &manager).await;
    let talk = crate::daemon::test_support::chat(&manager, "talk", "chat", Some(&repo), None).await;
    let mut process = crate::daemon::test_support::agent_process(&manager, &talk.id).await;
    crate::daemon::test_support::report_session(&manager, &talk.id, "s1").await;
    let selector = SpaceSelector::id(&talk.id);
    let state = |state| (manager.agents).set_agent_state(&*manager, &selector, state, None, None);
    state(AgentState::Working).await.unwrap();
    let assigned = |assignment: &str| {
        crate::config::permissions::PermissionsConfig::assigned(&[assignment.to_owned()]).unwrap()
    };

    let change = AgentChange {
        permissions: crate::config::permissions::PermissionChange {
            set: assigned("push=propose"),
            dropped: Vec::new(),
        },
        ..Default::default()
    };
    (manager.spaces)
        .convert(
            &*manager,
            &selector,
            Some(ModeName::DEFAULT),
            change,
            Caller::root(),
        )
        .await
        .unwrap();
    let (id, denied) = (talk.id.clone(), assigned("merge=deny"));
    (manager.store)
        .write(move |tx| {
            shoal_spaces::spaces::records::record_mode(tx, &id, &ModeName::CHAT, &denied)
        })
        .await
        .unwrap();
    state(AgentState::Idle).await.unwrap();
    relocate(&manager).await;
    process.wait().unwrap();

    let mut both = vec!["merge=deny".to_owned(), "push=propose".to_owned()];
    let last = only_last_session(&manager, &talk.id).await;
    let space = manager.spaces.space(&selector).await.unwrap();
    both.sort();
    for narrowing in [last.narrowing, space.narrowing] {
        let mut assignments = narrowing.assignments();
        assignments.sort();
        assert_eq!(assignments, both);
    }
}

#[tokio::test]
async fn an_undefined_mode_is_refused_with_how_a_space_is_named() {
    let (root, manager) = manager().await;
    manager.publish_config(global_config(TOOLS));
    let workspace = stopped_workspace(root.path(), &manager).await;
    let selector = SpaceSelector::id(&workspace.id);

    let refused = (manager.spaces)
        .convert(
            &*manager,
            &selector,
            Some("fix-login".into()),
            to("codex", None),
            Caller::root(),
        )
        .await
        .unwrap_err();
    assert_eq!(
        format!("{refused:#}"),
        "no mode fix-login; [modes.fix-login] in config defines one; to name a space, give its number, its ID or an issue or PR URL"
    );
}

#[tokio::test]
async fn a_space_has_its_new_mode_before_the_other_tool_starts() {
    let (root, manager) = manager().await;
    manager.publish_config(global_config(TOOLS));
    let workspace = stopped_workspace(root.path(), &manager).await;
    let selector = SpaceSelector::id(&workspace.id);

    (manager.spaces)
        .convert(
            &*manager,
            &selector,
            Some(ModeName::CHAT),
            to("codex", None),
            Caller::root(),
        )
        .await
        .unwrap();
    relocate(&manager).await;

    assert!(restore_queued(&manager, &workspace.id).await);
    let space = manager.spaces.space(&selector).await.unwrap();
    assert_eq!(space.mode, Some(ModeName::CHAT));
}

/// Neither a mode alone nor one that comes with another tool raises what
/// the space's own agent holds.
#[tokio::test]
async fn an_agent_converts_its_space_to_no_wider_mode() {
    let (root, manager) = manager().await;
    let modes = "[modes.lead.permissions]\nmerge = 'direct'\n";
    manager.publish_config(global_config(&format!("{TOOLS}{modes}")));
    let workspace = stopped_workspace(root.path(), &manager).await;
    let selector = SpaceSelector::id(&workspace.id);
    let itself = Caller::of_space(workspace.id.clone());

    for change in [AgentChange::default(), to("codex", None)] {
        let refused = (manager.spaces)
            .convert(&*manager, &selector, Some("lead".into()), change, &itself)
            .await
            .unwrap_err();
        assert!(
            format!("{refused:#}").contains("merge=direct"),
            "{refused:#}"
        );
    }
    assert!(!manager.spaces.converting(&workspace.id).await.unwrap());

    (manager.spaces)
        .convert(
            &*manager,
            &selector,
            Some("lead".into()),
            to("codex", None),
            Caller::root(),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn a_stopped_agents_work_goes_over_at_once_from_copies_of_its_sessions() {
    let (root, manager) = manager().await;
    manager.publish_config(global_config(TOOLS));
    let workspace = stopped_workspace(root.path(), &manager).await;
    let original = transcript(root.path(), "s1", "{\"turn\":1}\n");
    let selector = SpaceSelector::id(&workspace.id);

    let switched = (manager.spaces)
        .convert(
            &*manager,
            &selector,
            None,
            to("codex", Some("Focus on the test")),
            Caller::root(),
        )
        .await
        .unwrap();

    assert!(!switched.after_turn);
    relocate(&manager).await;
    assert_eq!(
        switched.from.as_ref().map(|agent| agent.name()),
        Some("claude")
    );
    let files = manager.spaces.attached_files(&selector).await.unwrap();
    let [copy] = files.as_slice() else {
        panic!("one copy: {files:?}");
    };
    assert_eq!(copy.source, FileSource::Handoff);
    let session = copy.session.as_ref().expect("the session it copies");
    assert_eq!(
        (session.agent.name(), session.session.as_str()),
        ("claude", "s1")
    );
    assert!(session.transcript);
    // The copy outlives its tool's own file.
    std::fs::remove_file(&original).unwrap();
    let copied = std::fs::read_to_string(copy.path().unwrap()).unwrap();
    assert_eq!(copied, "{\"turn\":1}\n");

    // Codex replaces Claude as the space's stopped agent, told where the
    // copy is, and starts at once.
    let last = only_last_session(&manager, &workspace.id).await;
    assert_eq!((last.agent.name(), last.session), ("codex", None));
    let brief = last.handoff.expect("the handoff brief");
    let shown = copy.path().unwrap().display().to_string();
    assert!(brief.told.contains(&shown), "{}", brief.told);
    assert_eq!(brief.note.as_deref(), Some("Focus on the test"));
    assert_eq!(last.mode, ModeName::DEFAULT);
    assert!(restore_queued(&manager, &workspace.id).await);
}

/// Shoal's own switch to a profile of the agent's harness resumes its
/// session from where the other profile keeps its sessions.
#[tokio::test]
async fn a_switch_to_a_profile_of_the_same_harness_resumes_the_session_there() {
    let (root, manager) = manager().await;
    let personal = root.path().join("personal");
    let profile = format!(
        "[agents.profiles.claude-personal]\nbase = 'claude'\nenv = {{ CLAUDE_CONFIG_DIR = '{}' }}\n",
        personal.display()
    );
    manager.publish_config(global_config(&format!("{TOOLS}{profile}")));
    let workspace = stopped_workspace(root.path(), &manager).await;
    transcript(root.path(), "s1", "{\"turn\":1}\n");

    let to = (
        "claude-personal".into(),
        shoal_core::agent_tiers::Continues::Resumes,
    );
    (manager.spaces)
        .switch_profile(&*manager, &workspace.id, to, "Its usage ran out.".into())
        .await
        .unwrap();
    relocate(&manager).await;

    let copied = personal.join("projects/repo/s1.jsonl");
    assert_eq!(std::fs::read_to_string(&copied).unwrap(), "{\"turn\":1}\n");
    let last = only_last_session(&manager, &workspace.id).await;
    let session = last.session.as_ref().map(|session| session.as_str());
    assert_eq!(
        (last.agent.name(), session),
        ("claude-personal", Some("s1"))
    );
    assert_eq!(last.handoff, None);
    let selector = SpaceSelector::id(&workspace.id);
    let files = manager.spaces.attached_files(&selector).await.unwrap();
    assert!(files.is_empty(), "{files:?}");
    assert!(restore_queued(&manager, &workspace.id).await);
}

#[tokio::test]
async fn a_running_agent_hands_over_once_its_turn_ends() {
    let (root, manager) = manager().await;
    manager.publish_config(global_config(TOOLS));
    let repo = repository_with_sessions(root.path(), &manager).await;
    let talk = crate::daemon::test_support::chat(&manager, "talk", "chat", Some(&repo), None).await;
    let mut process = crate::daemon::test_support::agent_process(&manager, &talk.id).await;
    crate::daemon::test_support::report_session(&manager, &talk.id, "s1").await;
    transcript(root.path(), "s1", "{}\n");
    let selector = SpaceSelector::id(&talk.id);
    let working = AgentState::Working;
    (manager.agents)
        .set_agent_state(&*manager, &selector, working, None, None)
        .await
        .unwrap();

    let switched = (manager.spaces)
        .convert(
            &*manager,
            &selector,
            None,
            to("codex", None),
            Caller::root(),
        )
        .await
        .unwrap();
    assert!(switched.after_turn);
    // Claude goes on with its turn.
    manager
        .spaces
        .relocate_finished_turns(&*manager)
        .await
        .unwrap();
    assert!(manager.spaces.converting(&talk.id).await.unwrap());
    assert!(
        manager
            .spaces
            .attached_files(&selector)
            .await
            .unwrap()
            .is_empty()
    );

    let idle = AgentState::Idle;
    (manager.agents)
        .set_agent_state(&*manager, &selector, idle, None, None)
        .await
        .unwrap();
    manager
        .spaces
        .relocate_finished_turns(&*manager)
        .await
        .unwrap();

    process.wait().unwrap();
    assert!(!manager.spaces.converting(&talk.id).await.unwrap());
    let last = only_last_session(&manager, &talk.id).await;
    assert_eq!(last.agent.name(), "codex");
    assert_eq!(last.mode, crate::model::chat_mode());
    let files = manager.spaces.attached_files(&selector).await.unwrap();
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(restore_queued(&manager, &talk.id).await);
}

#[tokio::test]
async fn removing_the_worktree_of_a_stopped_agent_leaves_it_stopped_in_the_checkout() {
    let (root, manager) = manager().await;
    let workspace = stopped_workspace(root.path(), &manager).await;

    let goes = (manager.spaces)
        .remove_worked_worktree(&*manager, &workspace.id)
        .await
        .unwrap();
    manager
        .spaces
        .relocate_finished_turns(&*manager)
        .await
        .unwrap();

    assert_eq!(goes, shoal_protocol::removal::WorktreeGoes::Shortly);
    let chat = manager.spaces.find_space(&workspace.id).await.unwrap();
    assert!(
        chat.is_some_and(|chat| chat.worktree().is_none()),
        "the worktree went"
    );
    let last = only_last_session(&manager, &workspace.id).await;
    assert_eq!(
        (last.agent.name(), last.mode),
        ("claude", crate::model::chat_mode())
    );
    assert!(!restore_queued(&manager, &workspace.id).await);
}

/// `shoal stop` keeps the agent's session in its stopped record, which the
/// chat its worktree's removal makes continues.
#[tokio::test]
async fn removing_the_worktree_of_an_agent_shoal_stop_stopped_keeps_its_session() {
    let (root, manager) = manager().await;
    let repo = repository_with_sessions(root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    let stopped = r#"{"agent":"claude","mode":"worker","stage":"stopped","session":"s1"}"#;
    (manager.agents)
        .seed_saved_json(&*manager, &workspace.id, &"stopped".into(), stopped)
        .await
        .unwrap();

    (manager.spaces)
        .remove_worked_worktree(&*manager, &workspace.id)
        .await
        .unwrap();
    (manager.spaces)
        .relocate_finished_turns(&*manager)
        .await
        .unwrap();

    let last = only_last_session(&manager, &workspace.id).await;
    assert!(last.session.is_some(), "{last:?}");
}

/// No agent starts in a space, a chat as a workspace, while the switch of
/// its stopped agent's work to another tool copies its sessions.
#[tokio::test]
async fn no_agent_is_admitted_while_a_switch_copies_the_sessions() {
    let (root, manager) = manager().await;
    let repo = repository_with_sessions(root.path(), &manager).await;
    let talk = crate::daemon::test_support::chat(&manager, "talk", "chat", Some(&repo), None).await;
    let selector = SpaceSelector::id(&talk.id);
    let taking = crate::daemon::conversions::handoff::Taking {
        agent: "codex".into(),
        mode: crate::model::chat_mode(),
        model: Default::default(),
        narrowing: Default::default(),
        narrowed_from: None,
        note: None,
        continues: None,
    };
    let id = talk.id.clone();
    (manager.store)
        .write(move |tx| {
            let execution = ExecutionId::generate();
            crate::daemon::conversions::pending::record_stopped_switch(tx, &id, execution, taking)
                .map(drop)
        })
        .await
        .unwrap();

    assert!(
        manager
            .agents
            .admit_agent(&*manager, &selector)
            .await
            .is_err()
    );
    let id = talk.id.clone();
    (manager.store)
        .write(move |tx| crate::daemon::conversions::pending::forget(tx, &id))
        .await
        .unwrap();
    assert!(
        manager
            .agents
            .admit_agent(&*manager, &selector)
            .await
            .is_ok()
    );
}

/// A kind conversion that hands a stopped agent's work to another tool is
/// refused, changing nothing, while an agent waits in the agent queue there,
/// which the handoff could not replace once the worktree is gone.
/// Removing a workspace's worktree waits while an agent's admission there
/// claims the space, so it never meets an agent that starts after it chose
/// the one that carries on.
#[tokio::test]
async fn removing_a_worked_worktree_waits_for_an_agent_s_admission() {
    let (root, manager) = manager().await;
    let repo = repository_with_sessions(root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let admitted = (manager.agents.admit_agent(&*manager, &selector))
        .await
        .unwrap();

    let converting = (manager.spaces).remove_worked_worktree(&*manager, &workspace.id);
    tokio::pin!(converting);
    tokio::select! {
        _ = &mut converting => panic!("removed while an agent was admitted there"),
        () = manager.claims.refused.notified() => {}
    }
    drop(admitted);

    // No agent ran there, so the worktree goes at once.
    let goes = converting.await.unwrap();
    assert_eq!(goes, shoal_protocol::removal::WorktreeGoes::Now);
}

/// The conversion of a chat of a new repository, which goes on once the
/// returned gate drops.
async fn paused_conversion(
    root: &Path,
    manager: &Arc<Manager>,
) -> (
    shoal_daemon_base::gates::Gate,
    tokio::task::JoinHandle<anyhow::Result<()>>,
) {
    let path = repository(root, "paused");
    let repo = (manager.repositories)
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let talk =
        crate::daemon::test_support::chat(manager, "talk", "worker", Some(&repo), None).await;
    let git = manager.gates.lock_git(&repo.id).await;
    let gate = manager.gates.git_gate(&repo.id);
    let queued = Arc::strong_count(&gate);
    let converting = tokio::spawn({
        let daemon: Arc<dyn shoal_spaces::daemon::Daemon> = manager.clone();
        let manager = manager.clone();
        async move {
            let conversion = shoal_spaces::conversions::WorkspaceConversion {
                head: shoal_spaces::workspace::added::AddedHead::Branch {
                    branch: "fix-paused".into(),
                    base: None,
                },
                issue: None,
                claim: Default::default(),
                path: None,
                git_profile: None,
                options: Default::default(),
            };
            let selector = SpaceSelector::id(&talk.id);
            (manager.spaces)
                .convert_to_workspace(&daemon, &selector, conversion, None, Caller::root())
                .await
                .map(drop)
        }
    });
    guard("the conversion at the Git gate", async {
        while Arc::strong_count(&gate) == queued {
            tokio::task::yield_now().await;
        }
    })
    .await;
    (git, converting)
}

#[tokio::test]
async fn an_agent_hands_over_while_a_conversion_of_another_repository_waits() {
    let (root, manager) = manager().await;
    manager.publish_config(global_config(TOOLS));
    let (git, converting) = paused_conversion(root.path(), &manager).await;
    let workspace = stopped_workspace(root.path(), &manager).await;
    transcript(root.path(), "s1", "{}\n");
    let selector = SpaceSelector::id(&workspace.id);

    let switching = (manager.spaces).convert(
        &*manager,
        &selector,
        None,
        to("codex", None),
        Caller::root(),
    );
    guard("the switch's record", switching).await.unwrap();
    guard("the hand-over", relocate(&manager)).await;

    let last = only_last_session(&manager, &workspace.id).await;
    assert_eq!(last.agent.name(), "codex");
    assert!(restore_queued(&manager, &workspace.id).await);
    assert!(!converting.is_finished());
    drop(git);
    guard("the paused conversion", converting)
        .await
        .unwrap()
        .ok();
}
