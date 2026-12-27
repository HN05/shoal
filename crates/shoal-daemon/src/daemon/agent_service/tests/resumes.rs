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
use shoal_protocol::reviews::{ReviewId, ReviewState, ReviewTarget};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::time::UnixTime;
use shoal_reviews::store;

/// A workspace `name` of a new repository.
async fn workspace(manager: &Manager, root: &tempfile::TempDir, name: &str) -> Workspace {
    let repo = register(manager, root, &format!("{name}-repo")).await;
    create(manager, &repo, name).await
}

/// Resume the agent of `workspace` as `resume` says, for the user.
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

/// The entries `outcome` queued, refusing any other outcome.
fn queued(outcome: ResumeOutcome) -> Vec<QueueEntry> {
    match outcome {
        ResumeOutcome::Queued { entries, .. } => entries,
        other => panic!("not queued: {other:?}"),
    }
}

/// Save the record of a claude agent stopped as `execution` in `workspace`.
async fn stop(manager: &Manager, workspace: &Workspace, execution: &str) {
    let record = r#"{"agent":"claude","mode":"worker","stage":"stopped"}"#;
    (manager
        .agents
        .seed_saved_json(manager, &workspace.id, &execution.into(), record))
    .await
    .unwrap();
}

/// Save a stopped command of `workspace` that runs `argv`.
async fn stop_command(manager: &Manager, workspace: &Workspace, argv: &[&str]) {
    (manager
        .agents
        .seed_stopped_command(manager, &workspace.id, &"make".into(), argv))
    .await
    .unwrap();
}

/// A claude agent of `workspace` running in the zmx session `session`.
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

/// An interrupted turn continues with a message that wakes its agent,
/// which the agent's wrapper prompts it with, and refuses a permission
/// change first, since the running agent keeps the launch it runs under.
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

/// A launch that failed to start queues again as it was under a new entry,
/// waiting for the queue, or starting at once with `now`.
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
        // A new entry ID, so that the failed start's worker acts on none
        // of it.
        assert_ne!(entries[0].id, entry.id);
        states.push(entries[0].state);
    }

    assert_eq!(states, [QueueState::Queued, QueueState::Starting]);
}

/// A stopped agent's restore queues as the limits allow, or starts at once
/// with `now`, under the permissions the resume changes.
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

/// A resume that names executions, as a move's restore of the agents it
/// stopped does, queues only their restores.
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

/// A last session continues at once when its space resumes alone, since
/// it holds no heavy slot, and otherwise waits in the queue.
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

/// Stopped commands without an agent go to the user once, and then
/// nothing of the space resumes.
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

/// A workspace whose setup failed is refused, naming `shoal setup`, even
/// with a stopped agent to restore.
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

/// A scoped process resumes the agents of the spaces below its own, not
/// its own, starting nothing past the limits its permission does not let
/// it.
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
    // Its `skip_queue` permission does not let it start a last session past
    // the limits without asking, so its resume of one space alone queues.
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

/// A discard of a space's agent takes its failed launch with its stopped
/// agent, so neither resumes any longer.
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

/// A discard leaves an agent its waiting wrapper restores, and discards
/// nothing in a space with only such an agent.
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

/// Mark `workspace` done for the user.
async fn mark_done(manager: &Manager, workspace: &Workspace) {
    let selector = SpaceSelector::id(&workspace.id);
    let attacher = &crate::daemon::workspace_files::Attacher::User;
    (manager.spaces)
        .mark_space_done(manager, &selector, Done::default(), attacher)
        .await
        .unwrap();
}

/// What the record of the agent stopped as `execution` names as its end.
async fn end_cause(manager: &Manager, execution: &str) -> Option<EndCause> {
    let record = manager.agents.saved_record(&execution.into()).await;
    record.and_then(|record| record.cause)
}

/// `shoal done` cancels an admitted restore with its completion, and the
/// agent stays to a resume, which withdraws the completion as it queues the
/// restore again.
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

/// Record the completion of `workspace` alone, as `shoal done` does once
/// its checks passed.
async fn record_done(manager: &Manager, workspace: &Workspace) {
    let id = workspace.id.clone();
    (manager.store)
        .write(move |tx| shoal_spaces::spaces::done::record_done(tx, &id))
        .await
        .unwrap();
}

/// A resume of a done space waits for the space's item claim, which work on
/// the space, such as `shoal done --undo`, holds.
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

/// A resume of unfinished work takes no item claim, so `shoal done` can
/// commit while the resume waits for the queue gate. The restore's
/// transaction withdraws that completion.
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

/// Refuse the removal of a completion, which a withdrawal makes.
async fn refuse_withdrawals(manager: &Manager) {
    use shoal_store::test_support::refusals::{Changes, Refusal};
    let refusal = Refusal::of(&["space_completion"], "disk full").only(Changes::Removals);
    refusal.impose_in(&manager.store).await.unwrap();
}

/// A resume whose withdrawal fails queues no restore, and the completion
/// and the stopped agent both stay.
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

/// The connection of a wrapper that restores, with no queue entry, the agent
/// of a workspace that another execution saved.
struct UnqueuedRestore {
    executing: tokio::task::JoinHandle<anyhow::Result<()>>,
    wrapper: tokio::io::BufReader<tokio::net::UnixStream>,
}

/// Register a wrapper in `workspace` with no queue entry, as one that runs
/// a restore in the terminal it was asked in, and report that it restored
/// the agent `saved` saved.
async fn restore_unqueued(
    manager: &std::sync::Arc<Manager>,
    workspace: &Workspace,
    saved: &str,
) -> UnqueuedRestore {
    use crate::daemon::execution_connection::{ExecutionContext, execute};
    use crate::protocol::{self, ExecutionEvent, Response};

    let wrapper = crate::process::identity::capture(std::process::id())
        .unwrap()
        .unwrap();
    let (client, server) = tokio::net::UnixStream::pair().unwrap();
    let executing = tokio::spawn(execute(
        server,
        1,
        manager.agents.clone(),
        manager.clone(),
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
        manager.gates.owned_operation().await,
    ));
    let mut connection = tokio::io::BufReader::new(client);
    let _: Response = protocol::read(&mut connection).await.unwrap();
    let saved = ExecutionId::from(saved);
    // The restore that starts it claimed it first.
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
    /// The next control the daemon sends the wrapper.
    async fn control(&mut self) -> crate::protocol::Control {
        crate::protocol::read(&mut self.wrapper).await.unwrap()
    }

    /// Report that the agent exited, and wait for the execution to end.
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

/// A wrapper that restores the agent of a done workspace without the queue
/// withdraws the completion as it records the agent's start.
#[tokio::test]
async fn an_unqueued_restore_withdraws_the_completion_with_its_start() {
    let (root, manager) = manager().await;
    let workspace = workspace(&manager, &root, "finished").await;
    stop(&manager, &workspace, "finished-agent").await;
    mark_done(&manager, &workspace).await;

    let mut restore = restore_unqueued(&manager, &workspace, "finished-agent").await;

    let control = restore.control().await;
    assert!(
        matches!(control, crate::protocol::Control::Started),
        "{control:?}"
    );
    let completion = manager.spaces.completion(&workspace.id).await.unwrap();
    assert_eq!(completion, None);
    let saved = manager.agents.saved_record(&"finished-agent".into()).await;
    assert!(saved.is_none(), "{saved:?}");
    restore.finish().await;
}

/// An unqueued restore whose withdrawal fails records no start, and the
/// completion and the stopped agent both stay.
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

/// The completion change that the hub learns of for `workspace`, last
/// issued.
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

/// A daemon that crashes right after `shoal done` commits, before its
/// follow-ups run, restarts with the requested, queued and admitted
/// restores cancelled, the notice recorded and the completion's change
/// queued for other machines.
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

/// A daemon that crashes right after a resume queued a done space's
/// restore, before its follow-ups run, restarts with the restore queued, the
/// completion withdrawn and the withdrawal queued for other machines.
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

/// Record a review of `workspace` that the agent of `reviewer` was asked to
/// write.
async fn request_review(
    manager: &Manager,
    workspace: &Workspace,
    reviewer: &Workspace,
) -> ReviewId {
    let (reviewed, reviewer) = (workspace.id.clone(), reviewer.id.clone());
    (manager.store)
        .write(move |tx| {
            let commits = store::Commits {
                head: &"head".into(),
                base: &"base".into(),
            };
            let asked = (&reviewer, &"claude".into());
            let target = ReviewTarget::Workspace;
            store::request(tx, &reviewed, &target, asked, commits, UnixTime::now())
        })
        .await
        .unwrap()
}

/// Save a claude reviewer in `reviewer` that a daemon stop stopped between
/// turns as `execution`.
async fn stop_reviewer(manager: &Manager, reviewer: &Workspace, execution: &str) {
    let record = r#"{"agent":"claude","mode":"review","stage":"stopped","turn":"idle","cause":{"kind":"daemon_stop"}}"#;
    (manager.agents)
        .seed_saved_json(manager, &reviewer.id, &execution.into(), record)
        .await
        .unwrap();
}

async fn unread(manager: &Manager, workspace: &Workspace) -> (bool, Vec<String>) {
    let unread = (manager.agents.unread_messages(&workspace.id).await).unwrap();
    let messages = unread.alerts.into_iter().map(|alert| alert.message);
    (unread.wakes, messages.collect())
}

/// An agent stopped between turns restores without a prompt of its own, so
/// the alert is what starts the turn that continues the review.
#[tokio::test]
async fn a_reviewer_resumed_after_a_daemon_stop_is_told_to_continue_its_pending_review() {
    let (root, manager) = manager().await;
    let repo = register(&manager, &root, "repo").await;
    let reviewed = create(&manager, &repo, "fix").await;
    let reviewer = create(&manager, &repo, "reviewer").await;
    let review = request_review(&manager, &reviewed, &reviewer).await;
    stop_reviewer(&manager, &reviewer, "first").await;
    assert_eq!(unread(&manager, &reviewer).await, (false, Vec::new()));

    queued(
        resume(&manager, &reviewer, AgentResume::default())
            .await
            .unwrap(),
    );
    let (wakes, messages) = unread(&manager, &reviewer).await;
    let selector = format!(
        "{}/review1",
        shoal_selectors::Selector::from(reviewed.number)
    );
    assert!(wakes);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains(&selector), "{messages:?}");

    // Resuming it again before it reads the alert adds none.
    queued(
        resume(&manager, &reviewer, AgentResume::default())
            .await
            .unwrap(),
    );
    assert_eq!(unread(&manager, &reviewer).await, (true, messages));
    assert!(unread(&manager, &reviewed).await.1.is_empty());
    let state = store::state(&manager.store.state(), review);
    assert_eq!(state, Some(ReviewState::Pending));
}

/// `shoal resume --focus` restores the agent itself, from what it claims.
#[tokio::test]
async fn a_restore_that_claims_a_stopped_reviewer_tells_it_to_continue_its_review() {
    let (root, manager) = manager().await;
    let repo = register(&manager, &root, "repo").await;
    let reviewed = create(&manager, &repo, "fix").await;
    let reviewer = create(&manager, &repo, "reviewer").await;
    request_review(&manager, &reviewed, &reviewer).await;
    stop_reviewer(&manager, &reviewer, "first").await;
    let claimant = shoal_core::process::identity::capture(std::process::id()).unwrap();
    let selector = SpaceSelector::id(&reviewer.id);
    (manager.agents)
        .claim_saved(&*manager, &selector, &"first".into(), claimant.unwrap())
        .await
        .unwrap();
    assert_eq!(unread(&manager, &reviewer).await.1.len(), 1);
}

#[tokio::test]
async fn a_reviewer_without_a_pending_review_is_told_nothing() {
    let (root, manager) = manager().await;
    let repo = register(&manager, &root, "repo").await;
    let reviewed = create(&manager, &repo, "fix").await;
    let reviewer = create(&manager, &repo, "reviewer").await;
    let review = request_review(&manager, &reviewed, &reviewer).await;
    manager.reviews.drop_request(review).await.unwrap();
    stop_reviewer(&manager, &reviewer, "first").await;
    queued(
        resume(&manager, &reviewer, AgentResume::default())
            .await
            .unwrap(),
    );
    assert!(unread(&manager, &reviewer).await.1.is_empty());
}
