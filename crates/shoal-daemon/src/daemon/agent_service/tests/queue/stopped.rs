use super::{connected_agent, create, limit_globally, queue, register, started};
use crate::daemon::scope::Caller;
use crate::{
    daemon::Manager,
    model::{Asleep, QueueEntry},
};
use crate::{
    daemon::{
        test_support::{global_config, manager},
        workspace_files::Attacher,
    },
    model::Workspace,
    state::QueueState::Queued,
};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::assignments::Done;
use shoal_protocol::space_names::SpaceSelector;
use std::collections::BTreeMap;

/// The variables the restores of these tests start with.
fn herdr() -> BTreeMap<String, String> {
    BTreeMap::from([("HERDR_ENV".into(), "1".into())])
}

/// Save the record of an agent stopped as `execution` in the space `id`.
async fn stop(manager: &Manager, id: &SpaceId, execution: &str, record: &str) {
    let execution = ExecutionId::from(execution);
    (manager
        .agents
        .seed_saved_json(manager, id, &execution, record))
    .await
    .unwrap();
}

/// Forget what `execution` saved, as a restore that took it does.
async fn restored(manager: &Manager, execution: &str) {
    let execution = ExecutionId::from(execution);
    (manager.agents.forget_saved_for_test(manager, &[execution]))
        .await
        .unwrap();
}

const STOPPED: &str = r#"{"agent":"claude","mode":"worker","stage":"stopped"}"#;

/// Save the record and restore request a signal stop leaves.
async fn signal_stop(manager: &Manager, id: &SpaceId, execution: &str) {
    stop(manager, id, execution, STOPPED).await;
    (manager
        .agents
        .seed_restore_request(manager, &execution.into(), herdr()))
    .await
    .unwrap();
}

/// The variables the restore requested for `execution` starts with.
async fn requested(
    manager: &Manager,
    workspace: &Workspace,
    execution: &str,
) -> Option<BTreeMap<String, String>> {
    (manager.agents.restore_requests_of(&workspace.id).await)
        .into_iter()
        .find_map(|(id, env)| (id == execution).then_some(env))
}

#[tokio::test]
async fn signal_stops_queue_their_restore_once_the_execution_has_ended() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false",
    ));
    let open = create(&manager, &repo, "open").await;
    let done = create(&manager, &repo, "done").await;
    let (running, _connection) = connected_agent(&manager, &open).await;
    signal_stop(&manager, &open.id, running.as_str()).await;
    signal_stop(&manager, &open.id, "ended").await;
    stop(&manager, &open.id, "manual", STOPPED).await;
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&done.id),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    signal_stop(&manager, &done.id, "finished").await;

    manager.agents.dispatch_queue(&*manager).await.unwrap();
    let entries = manager.agents.queue_entries(&*manager).await.unwrap();
    // Without a limit the daemon starts it at once, as its terminal would.
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].execution.as_ref().map(ExecutionId::as_str),
        Some("ended")
    );
    assert!(started(&entries[0].id));
    assert_eq!(requested(&manager, &open, "ended").await, None);
    // The running execution, like a done workspace's agent, keeps its request.
    assert_eq!(
        requested(&manager, &open, running.as_str()).await,
        Some(herdr())
    );
    assert_eq!(requested(&manager, &done, "finished").await, Some(herdr()));
}

/// The record of an agent stopped between turns.
const IDLE: &str = r#"{"agent":"claude","mode":"worker","stage":"stopped","turn":"idle"}"#;

/// The queued entry restoring `execution`.
async fn entry(manager: &Manager, execution: &str) -> QueueEntry {
    manager
        .agents
        .queue_entries(manager)
        .await
        .unwrap()
        .into_iter()
        .find(|entry| entry.execution.as_ref().map(ExecutionId::as_str) == Some(execution))
        .unwrap()
}

/// Why the agent of the workspace `name` is asleep and what wakes it.
async fn asleep(manager: &Manager, name: &str) -> Option<Asleep> {
    let id = manager.named(name).await;
    manager.spaces.workspace(&id).await.unwrap().asleep
}

/// Restoring a done chat's agent withdraws the chat's completion, as it
/// does a workspace's, so completion cleanup leaves the restored chat.
#[tokio::test]
async fn queueing_a_done_chats_restore_withdraws_its_completion() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let chat = crate::daemon::test_support::chat(&manager, "talk", "chat", Some(&repo), None).await;
    let selector = SpaceSelector::id(&chat.id);
    (manager
        .spaces
        .mark_space_done(&*manager, &selector, Done::default(), &Attacher::User))
    .await
    .unwrap();
    stop(&manager, &chat.id, "stopped-agent", STOPPED).await;

    (manager.agents.queue_stopped_restore(
        &*manager,
        &selector,
        &"stopped-agent".into(),
        (herdr(), false),
    ))
    .await
    .unwrap();

    assert_eq!(manager.spaces.completion(&chat.id).await.unwrap(), None);
}

#[tokio::test]
async fn a_signal_stopped_idle_agent_waits_for_an_update_unless_resumed() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    limit_globally(&manager, 1);
    let mut workspaces = Vec::new();
    for (name, record) in [("idle", IDLE), ("resumed", IDLE), ("working", STOPPED)] {
        let workspace = create(&manager, &repo, name).await;
        let execution = ExecutionId::from(format!("{name}-agent"));
        signal_stop(&manager, &workspace.id, execution.as_str()).await;
        stop(&manager, &workspace.id, execution.as_str(), record).await;
        workspaces.push(workspace);
    }
    // The idle agents hold no slot, so the one stopped mid-turn takes it.
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    let working = entry(&manager, "working-agent").await;
    assert!(started(&working.id) && !working.waits_for_update());
    for execution in ["idle-agent", "resumed-agent"] {
        let waiting = entry(&manager, execution).await;
        assert!(waiting.waits_for_update() && waiting.state == Queued);
    }

    // Resuming one keeps its place, and it waits only for a slot.
    manager
        .agents
        .queue_stopped_restore(
            &*manager,
            &manager.named("resumed").await,
            &ExecutionId::from("resumed-agent"),
            (herdr(), false),
        )
        .await
        .unwrap();
    assert!(!entry(&manager, "resumed-agent").await.waits_for_update());
    // Shoal brings the idle one back on its own; the resumed one waits for
    // its slot because the user asked for it.
    assert_eq!(
        asleep(&manager, "idle")
            .await
            .map(|asleep| asleep.wakes_when()),
        Some("an update arrives for it".into())
    );
    assert_eq!(asleep(&manager, "resumed").await, None);
    manager
        .agents
        .consume_queue_entry(&working.id, &workspaces[2].id)
        .await;
    restored(&manager, "working-agent").await;
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    let resumed = entry(&manager, "resumed-agent").await;
    assert!(started(&resumed.id));
    assert_eq!(entry(&manager, "idle-agent").await.state, Queued);

    // An update for the idle agent restores it once a slot is free.
    manager
        .agents
        .consume_queue_entry(&resumed.id, &workspaces[1].id)
        .await;
    restored(&manager, "resumed-agent").await;
    manager
        .coordination
        .send_space_message(
            &*manager,
            Caller::root(),
            &manager.named("idle").await,
            "Review requested".into(),
            Vec::new(),
        )
        .await
        .unwrap();
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(started(&entry(&manager, "idle-agent").await.id));
}

#[tokio::test]
async fn a_queued_restore_of_an_idle_agent_keeps_its_workspace_from_no_cleanup() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let idle = create(&manager, &repo, "idle").await;
    signal_stop(&manager, &idle.id, "idle-agent").await;
    stop(&manager, &idle.id, "idle-agent", IDLE).await;
    let working = create(&manager, &repo, "working").await;
    signal_stop(&manager, &working.id, "working-agent").await;
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(entry(&manager, "idle-agent").await.waits_for_update());
    assert!(
        manager
            .spaces
            .cleanup_candidacy(&*manager, &idle.id)
            .await
            .unwrap()
            .is_ok()
    );
    assert_eq!(
        manager
            .spaces
            .cleanup_candidacy(&*manager, &working.id)
            .await
            .unwrap(),
        Err(crate::model::CleanupReason::Recovering)
    );

    // An update gives the agent work, though no reading has found free disk
    // space for the new configuration, which holds its restore back.
    manager.publish_config(global_config(""));
    manager
        .coordination
        .send_space_message(
            &*manager,
            Caller::root(),
            &manager.named("idle").await,
            "Review requested".into(),
            Vec::new(),
        )
        .await
        .unwrap();
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert_eq!(entry(&manager, "idle-agent").await.state, Queued);
    assert_eq!(
        manager
            .spaces
            .cleanup_candidacy(&*manager, &idle.id)
            .await
            .unwrap(),
        Err(crate::model::CleanupReason::Recovering)
    );
}

#[tokio::test]
async fn a_stop_or_completion_keeps_stopped_agents_down() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    limit_globally(&manager, 1);
    let busy = create(&manager, &repo, "busy").await;
    let (_running, _connection) = connected_agent(&manager, &busy).await;
    // A signal stop's request that dispatch has not queued yet.
    let signalled = create(&manager, &repo, "signalled").await;
    signal_stop(&manager, &signalled.id, "requested").await;
    manager
        .agents
        .stop_space(
            &*manager,
            &manager.named("signalled").await,
            crate::daemon::executions::StopRequest::manual(),
        )
        .await
        .unwrap();
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(queue(&manager).await.is_empty());
    assert_eq!(requested(&manager, &signalled, "requested").await, None);
    // The record stays, naming the stop that cancelled its restore.
    assert_eq!(cause(&manager, "requested").await, Some(EndCause::UserStop));

    // A restore waiting when its assignment is done is cancelled.
    let finished = create(&manager, &repo, "finished").await;
    stop(&manager, &finished.id, "waiting", STOPPED).await;
    manager
        .agents
        .queue_stopped_restore(
            &*manager,
            &manager.named("finished").await,
            &ExecutionId::from("waiting"),
            (herdr(), false),
        )
        .await
        .unwrap();
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&finished.id),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    assert!(queue(&manager).await.is_empty());
    assert_eq!(cause(&manager, "waiting").await, Some(EndCause::WorkDone));
}

/// Cancelling a stopped agent's restore in the queue names that
/// cancellation in its record.
#[tokio::test]
async fn a_restore_cancelled_in_the_queue_names_its_cancellation() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    limit_globally(&manager, 1);
    let busy = create(&manager, &repo, "busy").await;
    let (_running, _connection) = connected_agent(&manager, &busy).await;
    let signalled = create(&manager, &repo, "signalled").await;
    signal_stop(&manager, &signalled.id, "requested").await;
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    let waiting = entry(&manager, "requested").await;
    assert_eq!(waiting.state, Queued);
    (manager
        .agents
        .queue_remove(&*manager, waiting.id.as_str(), Caller::root()))
    .await
    .unwrap();
    assert_eq!(
        cause(&manager, "requested").await,
        Some(EndCause::RestoreCancelled)
    );
}

/// The cause the record of the agent stopped as `execution` names; none
/// without a record.
async fn cause(manager: &Manager, execution: &str) -> Option<EndCause> {
    manager.agents.saved_record(&execution.into()).await?.cause
}

/// Whether the view shows the sleeping agent of the space `id` waiting for
/// healthy readings.
async fn viewed_readings(manager: &Manager, id: &SpaceId) -> Option<bool> {
    let current = manager.view.current().await.unwrap();
    (current.records.members()).find_map(|member| match &member.record {
        shoal_protocol::subscriptions::records::Record::Space(record) if &record.space.id == id => {
            record.space.asleep.as_ref().map(|asleep| asleep.readings)
        }
        _ => None,
    })
}

/// A config change commits nothing, so the view derives a sleeping agent's
/// record again on its own, a while after its last change.
#[tokio::test]
async fn the_view_shows_a_sleeping_agent_under_the_recovery_config_it_takes() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let recovery = |enabled: bool| {
        global_config(&format!(
            "[machine]\nmax_heavy_agents = 1\n[machine.overload.disk]\nenabled = false\n\
             [machine.overload.memory]\nenabled = false\n\
             [machine.overload.recovery]\nenabled = {enabled}"
        ))
    };
    manager.publish_config(recovery(false));
    let workspace = create(&manager, &repo, "idle").await;
    signal_stop(&manager, &workspace.id, "idle-agent").await;
    stop(&manager, &workspace.id, "idle-agent", IDLE).await;
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert_eq!(viewed_readings(&manager, &workspace.id).await, Some(false));
    let mut changes = manager.view.changes();

    tokio::time::pause();
    manager.publish_config(recovery(true));
    let refreshed = async {
        while viewed_readings(&manager, &workspace.id).await != Some(true) {
            changes.recv().await.unwrap();
        }
    };

    let refresh = crate::daemon::view::ASLEEP_REFRESH;
    (tokio::time::timeout(refresh * 2, refreshed))
        .await
        .expect("the view derives the sleeping agent again");
}

#[tokio::test]
async fn a_new_space_blocker_holds_an_automatic_restore_until_removal() {
    use shoal_protocol::protocol::SpaceChange;
    let (root, manager) = manager().await;
    let repo = register(&manager, &root, "repo").await;
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n[machine.overload.memory]\nenabled = false",
    ));
    let workspace = create(&manager, &repo, "waiting").await;
    let selector = SpaceSelector::id(&workspace.id);
    signal_stop(&manager, &workspace.id, "worker").await;
    let url = "https://github.com/team/app/pull/7";
    let set = async |change| {
        manager
            .spaces
            .set_space(&*manager, Caller::root(), &selector, change)
            .await
            .unwrap()
    };
    set(SpaceChange {
        add_blocker: vec![url.into()],
        ..Default::default()
    })
    .await;
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    let restore = entry(&manager, "worker").await;
    assert_eq!(restore.state, Queued);
    assert_eq!(restore.blockers, [url]);
    set(SpaceChange {
        remove_blocker: vec![url.into()],
        ..Default::default()
    })
    .await;
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(started(&restore.id), "{restore:?}");
}

#[tokio::test]
async fn an_idle_agent_receives_a_blocker_notice_when_an_alert_restores_it() {
    let (root, manager) = manager().await;
    let repo = register(&manager, &root, "repo").await;
    limit_globally(&manager, 1);
    let workspace = create(&manager, &repo, "idle").await;
    let selector = SpaceSelector::id(&workspace.id);
    signal_stop(&manager, &workspace.id, "idle-agent").await;
    let sleeping = r#"{"agent":"claude","mode":"worker","stage":"stopped","turn":"idle","cause":{"kind":"idle_sleep"}}"#;
    stop(&manager, &workspace.id, "idle-agent", sleeping).await;
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    let restore = entry(&manager, "idle-agent").await;
    assert!(restore.waits_for_update(), "{restore:?}");
    let change = shoal_protocol::protocol::SpaceChange {
        add_blocker: vec!["https://github.com/team/app/pull/7".into()],
        reason: Some("Waiting for storage".into()),
        ..Default::default()
    };
    manager
        .spaces
        .set_space(&*manager, Caller::root(), &selector, change)
        .await
        .unwrap();
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert_eq!(entry(&manager, "idle-agent").await.state, Queued);
    manager
        .coordination
        .send_space_message(
            &*manager,
            Caller::root(),
            &selector,
            "Review requested".into(),
            Vec::new(),
        )
        .await
        .unwrap();
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(started(&restore.id), "{restore:?}");
    let messages = manager
        .agents
        .agent_messages(&*manager, &selector)
        .await
        .unwrap();
    assert!(
        messages
            .iter()
            .any(|message| message.message.contains("Waiting for storage")),
        "{messages:?}"
    );
}
