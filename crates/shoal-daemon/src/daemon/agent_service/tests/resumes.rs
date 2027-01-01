use crate::daemon::scope::Caller;
use std::time::Duration;

use super::queue::{add, create, register};
use crate::{
    config::permissions::PermissionChange,
    daemon::{Manager, executions::ExecutionKind, test_support::manager},
    model::{AgentResume, QueueEntry, ResumeOutcome, Workspace},
    sessions::{HostName, Origin},
    state::{AgentState, QueueKind, QueueState, WorkspaceState},
};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::assignments::Done;
use shoal_protocol::executions::TrackedAgent;
use shoal_protocol::space_names::SpaceSelector;

async fn workspace(manager: &Manager, root: &tempfile::TempDir, name: &str) -> Workspace {
    let repo = register(manager, root, &format!("{name}-repo")).await;
    create(manager, &repo, name).await
}

async fn resume(
    manager: &Manager,
    workspace: &Workspace,
    resume: AgentResume,
) -> anyhow::Result<ResumeOutcome> {
    let space = SpaceSelector::id(&workspace.id);
    (manager
        .agents
        .resume_space(manager, Caller::root(), &space, resume))
    .await
}

fn queued(outcome: ResumeOutcome) -> Vec<QueueEntry> {
    match outcome {
        ResumeOutcome::Queued { entries, .. } => entries,
        other => panic!("not queued: {other:?}"),
    }
}

async fn stop(manager: &Manager, workspace: &Workspace, execution: &str) {
    let record = r#"{"agent":"claude","mode":"worker","stage":"stopped"}"#;
    (manager
        .agents
        .seed_saved_json(manager, &workspace.id, &execution.into(), record))
    .await
    .unwrap();
}

async fn stop_command(manager: &Manager, workspace: &Workspace, argv: &[&str]) {
    (manager
        .agents
        .seed_stopped_command(manager, &workspace.id, &"make".into(), argv))
    .await
    .unwrap();
}

async fn placed_agent(manager: &Manager, workspace: &Workspace, session: &str) -> ExecutionId {
    let origin = Origin::created(HostName::Zmx, session.into());
    let request = crate::daemon::executions::ExecutionRequest {
        place: Some(crate::daemon::places::ExecutionPlace {
            origin,
            agent: true,
        }),
        ..Default::default()
    };
    let selector = SpaceSelector::id(&workspace.id);
    let kind = ExecutionKind::Command;
    let started = (manager.agents)
        .begin_execution_placed(manager, &selector, None, kind, Caller::root(), request)
        .await
        .unwrap();
    let id = started.plan.id;
    let agent = TrackedAgent::named("claude");
    (manager.agents)
        .track_agent(
            manager,
            &id,
            &agent,
            &workspace.id,
            &workspace.name,
            true,
            Duration::ZERO,
        )
        .await;
    id
}

#[tokio::test]
async fn an_interrupted_turn_continues_with_a_message_that_wakes_its_agent() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "fix").await;
    let id = placed_agent(&manager, &workspace, "fix-session").await;
    let selector = SpaceSelector::id(&workspace.id);
    (manager.agents)
        .set_agent_state(
            &*manager,
            &selector,
            AgentState::Working,
            Some(id.clone()),
            None,
        )
        .await
        .unwrap();
    (manager.agents)
        .interrupt_turn(&*manager, &selector, id)
        .await
        .unwrap();

    let changing = AgentResume {
        change: Some(PermissionChange::assigned("push=direct").unwrap()),
        ..AgentResume::default()
    };
    assert!(resume(&manager, &workspace, changing).await.is_err());
    let unread = || manager.agents.unread_messages(&workspace.id);
    assert!(!unread().await.unwrap().wakes);

    let outcome = resume(&manager, &workspace, AgentResume::default()).await;
    assert_eq!(
        outcome.unwrap(),
        ResumeOutcome::Continued {
            agent: Some("claude".into())
        }
    );
    let unread = unread().await.unwrap();
    let messages: Vec<_> = (unread.alerts.iter())
        .map(|alert| alert.message.as_str())
        .collect();
    assert_eq!(
        (unread.wakes, messages),
        (true, vec![shoal_agents::resumes::CONTINUE_MESSAGE])
    );
}

#[tokio::test]
async fn a_failed_launch_queues_again() {
    let (root, manager) = manager().await;
    let repo = register(&manager, &root, "repo").await;
    let mut failed = Vec::new();
    for name in ["later", "now"] {
        let entry = add(&manager, &repo, name).await.entry.unwrap();
        (manager.agents)
            .fail_queue_entry(&*manager, &entry.id, "the place did not open")
            .await
            .unwrap();
        failed.push(entry);
    }
    let spaces = manager.spaces.list_workspaces().await.unwrap();

    let mut states = Vec::new();
    for (entry, now) in failed.iter().zip([false, true]) {
        let space = spaces.iter().find(|space| Some(&space.id) == entry.space());
        let resume_it = AgentResume {
            now,
            ..AgentResume::default()
        };
        let entries = queued(resume(&manager, space.unwrap(), resume_it).await.unwrap());
        assert_ne!(entries[0].id, entry.id);
        states.push(entries[0].state);
    }

    assert_eq!(states, [QueueState::Queued, QueueState::Starting]);
}

#[tokio::test]
async fn a_stopped_agent_queues_its_restore() {
    let (root, manager) = manager().await;
    let later = workspace(&manager, &root, "later").await;
    let now = workspace(&manager, &root, "now").await;
    stop(&manager, &later, "later-agent").await;
    stop(&manager, &now, "now-agent").await;
    let change = PermissionChange::assigned("push=direct").unwrap();

    let resumed = AgentResume {
        change: Some(change.clone()),
        ..AgentResume::default()
    };
    let later_entries = queued(resume(&manager, &later, resumed).await.unwrap());
    let resumed_now = AgentResume {
        now: true,
        ..AgentResume::default()
    };
    let now_entries = queued(resume(&manager, &now, resumed_now).await.unwrap());

    let described = |entries: &[QueueEntry]| {
        (entries.iter())
            .map(|entry| (entry.kind, entry.execution.clone().unwrap(), entry.state))
            .collect::<Vec<_>>()
    };
    let (restore, later_agent) = (QueueKind::Restore, ExecutionId::from("later-agent"));
    assert_eq!(
        described(&later_entries),
        [(restore, later_agent.clone(), QueueState::Queued)]
    );
    assert_eq!(
        described(&now_entries),
        [(restore, "now-agent".into(), QueueState::Starting)]
    );
    let record = manager.agents.saved_record(&later_agent).await.unwrap();
    assert_eq!(record.narrowing, change.set);
}

async fn opens_with_updates(manager: &Manager, workspace: &Workspace) -> bool {
    let space = SpaceSelector::id(&workspace.id);
    manager.updates_waiting(&space).await.unwrap()
}

async fn stop_idle_with(
    manager: &Manager,
    workspace: &Workspace,
    alert: shoal_daemon_base::alerts::NewAlert,
) {
    stop_idle(manager, workspace).await;
    (manager.agents)
        .queue_alert(manager, &workspace.id, alert, false)
        .await
        .unwrap();
}

fn now() -> AgentResume {
    AgentResume {
        now: true,
        ..AgentResume::default()
    }
}

#[tokio::test]
async fn a_resumed_agent_opens_with_a_message_sent_while_it_was_stopped() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "fix").await;
    let message = shoal_daemon_base::alerts::NewAlert {
        sender: shoal_daemon_base::alerts::Sender::User,
        ..passive_notice()
    };
    stop_idle_with(&manager, &workspace, message).await;
    assert!(!opens_with_updates(&manager, &workspace).await);

    let entries = queued(resume(&manager, &workspace, now()).await.unwrap());

    assert_eq!(entries[0].state, QueueState::Starting);
    assert!(opens_with_updates(&manager, &workspace).await);
}

async fn sent_wakes(manager: &Manager, workspace: &Workspace) -> bool {
    let to = shoal_protocol::protocol::AlertTarget::Space {
        space: SpaceSelector::id(&workspace.id),
    };
    let message = crate::daemon::alerts::Outgoing::text("Rebase onto main".into());
    (manager.coordination)
        .send_alert(manager, Caller::root(), to, message)
        .await
        .unwrap();
    (manager.agents.unread_messages(&workspace.id).await)
        .unwrap()
        .wakes
}

async fn stop_idle(manager: &Manager, workspace: &Workspace) {
    let record = r#"{"agent":"claude","mode":"worker","stage":"stopped","turn":"idle"}"#;
    (manager.agents)
        .seed_saved_json(manager, &workspace.id, &"idle".into(), record)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_message_sent_after_a_resume_starts_the_agents_turn() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "fix").await;
    stop_idle(&manager, &workspace).await;

    let entries = queued(resume(&manager, &workspace, now()).await.unwrap());

    assert_eq!(entries[0].state, QueueState::Starting);
    assert!(sent_wakes(&manager, &workspace).await);
}

#[tokio::test]
async fn a_message_leaves_a_stopped_agent_asleep() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "fix").await;
    stop_idle(&manager, &workspace).await;

    assert!(!sent_wakes(&manager, &workspace).await);
}

#[tokio::test]
async fn a_resumed_agent_opens_without_a_routine_notice() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "fix").await;
    stop_idle_with(&manager, &workspace, passive_notice()).await;

    queued(resume(&manager, &workspace, now()).await.unwrap());

    assert!(!opens_with_updates(&manager, &workspace).await);
}

fn passive_notice() -> shoal_daemon_base::alerts::NewAlert {
    use shoal_daemon_base::alerts::{About, AlertKind, NewAlert};
    NewAlert::shoal(
        AlertKind::Message,
        About::default(),
        "Rebase onto main".into(),
    )
    .waking(false)
}

#[tokio::test]
async fn a_resume_of_named_executions_restores_only_theirs() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "fix").await;
    for execution in ["moved", "also-moved", "earlier"] {
        stop(&manager, &workspace, execution).await;
    }

    let named = AgentResume {
        executions: ["moved".into(), "also-moved".into()].into(),
        ..AgentResume::default()
    };
    let entries = queued(resume(&manager, &workspace, named).await.unwrap());

    let mut restored: Vec<_> = (entries.iter())
        .map(|entry| entry.execution.clone().unwrap())
        .collect();
    restored.sort();
    assert_eq!(restored, [ExecutionId::from("also-moved"), "moved".into()]);
}

#[tokio::test]
async fn a_last_session_resumed_alone_continues_at_once() {
    let (root, manager) = manager().await;
    let alone = workspace(&manager, &root, "alone").await;
    let together = workspace(&manager, &root, "together").await;
    let agent = TrackedAgent::named("claude");
    for (workspace, execution) in [(&alone, "alone-last"), (&together, "together-last")] {
        let execution = ExecutionId::from(execution);
        (manager
            .agents
            .seed_exited(&*manager, &workspace.id, &execution, &agent))
        .await
        .unwrap();
    }

    let resumed_alone = AgentResume {
        alone: true,
        ..AgentResume::default()
    };
    let alone_entries = queued(resume(&manager, &alone, resumed_alone).await.unwrap());
    let together_entries = queued(
        resume(&manager, &together, AgentResume::default())
            .await
            .unwrap(),
    );

    let states = [&alone_entries[0], &together_entries[0]].map(|entry| entry.state);
    assert_eq!(states, [QueueState::Starting, QueueState::Queued]);
}

#[tokio::test]
async fn stopped_commands_alone_are_reported_once() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "fix").await;
    stop_command(&manager, &workspace, &["make", "test"]).await;

    let first = resume(&manager, &workspace, AgentResume::default()).await;
    let second = resume(&manager, &workspace, AgentResume::default()).await;

    let commands = vec![vec!["make".to_owned(), "test".to_owned()]];
    assert_eq!(first.unwrap(), ResumeOutcome::Commands { commands });
    assert!(matches!(second.unwrap(), ResumeOutcome::Nothing { .. }));
}

#[tokio::test]
async fn a_workspace_whose_setup_failed_is_refused() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "fix").await;
    stop(&manager, &workspace, "agent").await;
    (manager.spaces)
        .set_state(&workspace.id, WorkspaceState::Failed, None)
        .await
        .unwrap();

    let refused = resume(&manager, &workspace, AgentResume::default()).await;

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("shoal setup"), "{error}");
    assert!(
        manager
            .agents
            .queue_entries(&*manager)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_scoped_process_resumes_only_the_spaces_below_its_own() {
    let (root, manager) = manager().await;
    let parent = workspace(&manager, &root, "parent").await;
    let child = workspace(&manager, &root, "child").await;
    let (below, above) = (child.id.clone(), parent.id.clone());
    (manager.store)
        .write(move |tx| {
            crate::daemon::tree::set_parent(tx, &below, &crate::daemon::tree::Parent::by_id(above))
        })
        .await
        .unwrap();
    let token = shoal_protocol::scope_tokens::ScopeToken::from("parent-token");
    let scope = crate::daemon::scope::Caller::of_space(parent.id.clone());
    (manager.agents.executions())
        .issue_scope(token.clone(), scope)
        .await;

    let mut allowed = Vec::new();
    for space in [&parent, &child] {
        let mut request = crate::protocol::AgentMethod::ResumeAgent {
            space: SpaceSelector::id(&space.id),
            resume: AgentResume::default(),
        };
        let authorized = crate::daemon::scope::authorize(&manager, Some(&token), &mut request);
        allowed.push(authorized.await.is_ok());
    }
    let mut alone = crate::protocol::AgentMethod::ResumeAgent {
        space: SpaceSelector::id(&child.id),
        resume: AgentResume {
            alone: true,
            ..AgentResume::default()
        },
    };
    (crate::daemon::scope::authorize(&manager, Some(&token), &mut alone))
        .await
        .unwrap();

    assert_eq!(allowed, [false, true]);
    let crate::protocol::AgentMethod::ResumeAgent { resume, .. } = alone else {
        unreachable!("the request stays a resume");
    };
    assert!(!resume.alone);
}

#[tokio::test]
async fn a_discard_takes_the_failed_launch_with_the_stopped_agent() {
    let (root, manager) = manager().await;
    let repo = register(&manager, &root, "repo").await;
    let entry = add(&manager, &repo, "work").await.entry.unwrap();
    (manager.agents)
        .fail_queue_entry(&*manager, &entry.id, "the place did not open")
        .await
        .unwrap();
    let workspaces = manager.spaces.list_workspaces().await.unwrap();
    let workspace = (workspaces.iter())
        .find(|space| Some(&space.id) == entry.space())
        .unwrap();
    stop(&manager, workspace, "agent").await;

    let selector = SpaceSelector::id(&workspace.id);
    let discarded = (manager.agents)
        .discard_space_agent(&*manager, &selector, None)
        .await
        .unwrap();

    let launch = discarded.launch.map(|launch| launch.id);
    assert_eq!(
        (discarded.executions, launch),
        (vec![ExecutionId::from("agent")], Some(entry.id))
    );
    let outcome = resume(&manager, workspace, AgentResume::default()).await;
    assert!(matches!(outcome.unwrap(), ResumeOutcome::Nothing { .. }));
}

#[tokio::test]
async fn a_discard_leaves_an_agent_its_wrapper_waits_to_restore() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "asleep").await;
    let wrapper = crate::process::identity::capture(std::process::id())
        .unwrap()
        .unwrap();
    let record = serde_json::json!({
        "agent": "claude", "mode": "worker", "stage": "stopped", "waiting": wrapper,
    });
    (manager.agents)
        .seed_saved_json(
            &*manager,
            &workspace.id,
            &"asleep-agent".into(),
            &record.to_string(),
        )
        .await
        .unwrap();

    let selector = SpaceSelector::id(&workspace.id);
    let discarded = (manager.agents)
        .discard_space_agent(&*manager, &selector, None)
        .await
        .unwrap();

    assert!(discarded.is_empty());
    let asleep = ExecutionId::from("asleep-agent");
    assert!(manager.agents.saved_record(&asleep).await.is_some());
}

#[tokio::test]
async fn editing_a_stopped_space_leaves_its_agent_down_and_keeps_the_wait_on_resume() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "fix").await;
    stop(&manager, &workspace, "agent").await;
    let space = SpaceSelector::id(&workspace.id);
    let run = "https://github.com/team/app/actions/runs/9";
    let change = shoal_protocol::protocol::SpaceChange {
        add_blocker: vec![run.to_owned()],
        ..Default::default()
    };
    manager
        .spaces
        .set_space(&*manager, Caller::root(), &space, change)
        .await
        .unwrap();
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(
        manager
            .agents
            .queue_entries(&*manager)
            .await
            .unwrap()
            .is_empty()
    );
    let entries = queued(
        resume(&manager, &workspace, AgentResume::default())
            .await
            .unwrap(),
    );
    assert_eq!(entries.len(), 1);
    let progress = manager
        .spaces
        .space_progress(&space)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(progress.blockers[0].target, run);
}

async fn mark_done(manager: &Manager, workspace: &Workspace) {
    let selector = SpaceSelector::id(&workspace.id);
    let attacher = &crate::daemon::workspace_files::Attacher::User;
    (manager.spaces)
        .mark_space_done(manager, &selector, Done::default(), attacher)
        .await
        .unwrap();
}

async fn end_cause(manager: &Manager, execution: &str) -> Option<EndCause> {
    let record = manager.agents.saved_record(&execution.into()).await;
    record.and_then(|record| record.cause)
}

#[tokio::test]
async fn done_cancels_an_admitted_restore_and_a_resume_withdraws_it() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "finished").await;
    stop(&manager, &workspace, "finished-agent").await;
    let now = AgentResume {
        now: true,
        ..AgentResume::default()
    };
    let entries = queued(resume(&manager, &workspace, now).await.unwrap());
    assert_eq!(entries[0].state, QueueState::Starting);

    mark_done(&manager, &workspace).await;

    assert!(manager.agents.restores_underway(&workspace.id).is_empty());
    let cause = end_cause(&manager, "finished-agent").await;
    assert_eq!(cause, Some(EndCause::WorkDone));
    let resumed = queued(
        resume(&manager, &workspace, AgentResume::default())
            .await
            .unwrap(),
    );
    assert_eq!(resumed.len(), 1);
    let completion = manager.spaces.completion(&workspace.id).await.unwrap();
    assert_eq!(completion, None);
}

async fn record_done(manager: &Manager, workspace: &Workspace) {
    let id = workspace.id.clone();
    (manager.store)
        .write(move |tx| shoal_spaces::spaces::done::record_done(tx, &id))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_resume_of_a_done_space_waits_for_its_item_claim() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "finished").await;
    stop(&manager, &workspace, "finished-agent").await;
    record_done(&manager, &workspace).await;
    let held = manager.claims.space_items([&workspace.id]).await.unwrap();

    let resuming = resume(&manager, &workspace, AgentResume::default());
    tokio::pin!(resuming);
    tokio::select! {
        resumed = &mut resuming => panic!("resumed under the item claim: {resumed:?}"),
        _ = manager.claims.refused.notified() => {}
    }
    assert!(manager.agents.restores_underway(&workspace.id).is_empty());
    held.release().await.unwrap();

    assert_eq!(queued(resuming.await.unwrap()).len(), 1);
    let completion = manager.spaces.completion(&workspace.id).await.unwrap();
    assert_eq!(completion, None);
}

#[tokio::test]
async fn a_completion_recorded_while_a_resume_waits_for_the_gate_is_withdrawn() {
    use shoal_daemon_base::claims::{ClaimKind, Wanted};
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "finished").await;
    stop(&manager, &workspace, "finished-agent").await;
    let admission = Wanted::sole(ClaimKind::QueueAdmission);
    let admitting = manager.claims.take(admission).await.unwrap();

    let resuming = resume(&manager, &workspace, AgentResume::default());
    tokio::pin!(resuming);
    tokio::select! {
        resumed = &mut resuming => panic!("resumed during an admission: {resumed:?}"),
        _ = manager.claims.refused.notified() => {}
    }
    record_done(&manager, &workspace).await;
    admitting.release().await.unwrap();

    assert_eq!(queued(resuming.await.unwrap()).len(), 1);
    let completion = manager.spaces.completion(&workspace.id).await.unwrap();
    assert_eq!(completion, None);
}

async fn refuse_withdrawals(manager: &Manager) {
    use shoal_store::test_support::refusals::{Changes, Refusal};
    let refusal = Refusal::of(&["space_completion"], "disk full").only(Changes::Removals);
    refusal.impose_in(&manager.store).await.unwrap();
}

#[tokio::test]
async fn a_failed_withdrawal_leaves_the_restore_unqueued() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "finished").await;
    stop(&manager, &workspace, "finished-agent").await;
    mark_done(&manager, &workspace).await;
    refuse_withdrawals(&manager).await;

    let resumed = resume(&manager, &workspace, AgentResume::default()).await;

    let error = format!("{:#}", resumed.unwrap_err());
    assert!(error.contains("disk full"), "{error}");
    assert!(manager.agents.restores_underway(&workspace.id).is_empty());
    let completion = manager.spaces.completion(&workspace.id).await.unwrap();
    assert!(completion.is_some());
    let saved = manager.agents.saved_record(&"finished-agent".into()).await;
    assert!(saved.is_some());
}

struct UnqueuedRestore {
    executing: tokio::task::JoinHandle<anyhow::Result<()>>,
    wrapper: tokio::io::BufReader<tokio::net::UnixStream>,
}

async fn restore_unqueued(
    manager: &std::sync::Arc<Manager>,
    workspace: &Workspace,
    saved: &str,
) -> UnqueuedRestore {
    use crate::daemon::execution_connection::ExecutionContext;
    use crate::daemon::test_support::registering::{Registered, register_slowly};
    use crate::protocol::{self, Body, ExecutionEvent};

    let wrapper = crate::process::identity::capture(std::process::id())
        .unwrap()
        .unwrap();
    let Registered {
        reply,
        wrapper_side: mut connection,
        executing,
    } = register_slowly(
        manager,
        1,
        ExecutionContext {
            worktree: None,
            space: SpaceSelector::id(&workspace.id),
            wrapper: wrapper.clone(),
            kind: ExecutionKind::Command,
            agent: Some(TrackedAgent::named("claude")),
            recover: false,
            reattach: true,
            job: false,
            jobserver: false,
            shoal_run: false,
            cache_claim: None,
            publish: false,
            caller: Caller::root().clone(),
            queue_entry: None,
            demo: None,
            origin: None,
            merge: None,
        },
    )
    .await;
    assert!(matches!(reply, Body::Execution(_)), "{reply:?}");
    let saved = ExecutionId::from(saved);
    manager.agents.claim_saved_for_test(&saved).await.unwrap();
    let started = ExecutionEvent::Started {
        account: None,
        child: None,
        group_id: wrapper.pid,
        restored: true,
        restored_from: vec![saved],
        reports_status: false,
    };
    protocol::write(connection.get_mut(), &started)
        .await
        .unwrap();
    UnqueuedRestore {
        executing,
        wrapper: connection,
    }
}

impl UnqueuedRestore {
    async fn control(&mut self) -> crate::protocol::Control {
        crate::protocol::read(&mut self.wrapper).await.unwrap()
    }

    async fn finish(mut self) {
        use crate::protocol::{self, Control, ExecutionEvent};
        let finished = ExecutionEvent::Finished {
            exit_code: 0,
            error: None,
            memory: None,
        };
        protocol::write(self.wrapper.get_mut(), &finished)
            .await
            .unwrap();
        loop {
            match self.control().await {
                Control::Finished { .. } => break,
                Control::ProgramStatus { .. } => {}
                control => panic!("expected the execution to finish, got {control:?}"),
            }
        }
        self.executing.await.unwrap().unwrap();
    }
}

#[tokio::test]
async fn an_unqueued_restore_withdraws_the_completion_with_its_start() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "finished").await;
    stop(&manager, &workspace, "finished-agent").await;
    mark_done(&manager, &workspace).await;

    let mut restore = restore_unqueued(&manager, &workspace, "finished-agent").await;

    crate::daemon::test_support::registering::read_started(&mut restore.wrapper).await;
    let completion = manager.spaces.completion(&workspace.id).await.unwrap();
    assert_eq!(completion, None);
    let saved = manager.agents.saved_record(&"finished-agent".into()).await;
    assert!(saved.is_none(), "{saved:?}");
    restore.finish().await;
}

#[tokio::test]
async fn a_failed_withdrawal_leaves_an_unqueued_restore_unrecorded() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "finished").await;
    stop(&manager, &workspace, "finished-agent").await;
    mark_done(&manager, &workspace).await;
    refuse_withdrawals(&manager).await;

    let restore = restore_unqueued(&manager, &workspace, "finished-agent").await;

    let ended = restore.executing.await.unwrap();
    let completion = manager.spaces.completion(&workspace.id).await.unwrap();
    assert!(completion.is_some(), "{ended:?}");
    let saved = manager.agents.saved_record(&"finished-agent".into()).await;
    assert!(saved.is_some(), "{ended:?}");
}

async fn completion_notice(
    manager: &Manager,
    workspace: &Workspace,
) -> Option<shoal_protocol::hub::notices::CompletionNotice> {
    let id = workspace.id.clone();
    (manager.store)
        .read(move |db| Ok(shoal_hub::notices::sequence(db.state(), &id).completion))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_restart_after_done_commits_runs_no_cancelled_restore() {
    use crate::daemon::notifications::AlertKind;
    use crate::daemon::test_support::overload::restart;
    use shoal_protocol::hub::notices::CompletionNotice;
    use std::collections::BTreeMap;
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "finished").await;
    let selector = SpaceSelector::id(&workspace.id);
    for execution in ["requested", "queued", "admitted"] {
        stop(&manager, &workspace, execution).await;
    }
    (manager.agents)
        .seed_restore_request(&*manager, &"requested".into(), BTreeMap::new())
        .await
        .unwrap();
    (manager.agents)
        .queue_stopped_restore(&*manager, &selector, &"queued".into(), BTreeMap::new())
        .await
        .unwrap();
    let admitted = (manager.agents)
        .start_stopped_restore(&*manager, &selector, &"admitted".into(), BTreeMap::new())
        .await
        .unwrap();
    assert_eq!(admitted.state, QueueState::Starting);

    let committed = manager.spaces.commit_done_for_test(&*manager, &selector);
    drop(committed.await.unwrap());
    let reopened = restart(&manager).await;
    reopened.agents.queue_requested_restores(&*reopened).await;

    let underway = reopened.agents.restores_underway(&workspace.id);
    assert!(underway.is_empty(), "{underway:?}");
    for execution in ["requested", "queued", "admitted"] {
        let cause = end_cause(&reopened, execution).await;
        assert_eq!(cause, Some(EndCause::WorkDone), "{execution}");
    }
    let alerts = reopened.notifications.list(true, 100).await.unwrap();
    assert!(
        alerts
            .iter()
            .any(|alert| alert.kind == AlertKind::SpaceDone),
        "{alerts:?}"
    );
    let notice = completion_notice(&reopened, &workspace).await;
    assert!(
        matches!(notice, Some(CompletionNotice::Completed(_))),
        "{notice:?}"
    );
    reopened.store.shutdown().await;
}

#[tokio::test]
async fn a_restart_after_a_resume_commits_keeps_the_withdrawal() {
    use crate::daemon::test_support::overload::restart;
    use shoal_protocol::hub::notices::CompletionNotice;
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "finished").await;
    let selector = SpaceSelector::id(&workspace.id);
    stop(&manager, &workspace, "finished-agent").await;
    mark_done(&manager, &workspace).await;

    let execution = ExecutionId::from("finished-agent");
    let recorded = (manager.agents)
        .record_stopped_restore_for_test(&*manager, &selector, &execution)
        .await;
    drop(recorded.unwrap());
    let reopened = restart(&manager).await;

    let underway = reopened.agents.restores_underway(&workspace.id);
    assert!(underway.contains(&execution), "{underway:?}");
    let completion = reopened.spaces.completion(&workspace.id).await.unwrap();
    assert_eq!(completion, None);
    let notice = completion_notice(&reopened, &workspace).await;
    assert!(
        matches!(notice, Some(CompletionNotice::Undone(_))),
        "{notice:?}"
    );
    reopened.store.shutdown().await;
}
