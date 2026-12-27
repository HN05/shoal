use shoal_protocol::progress::ProgressChange;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::subscriptions::records::{Record, RecordKind};

use super::*;
use crate::daemon::test_support;

fn keys(changes: &[Arc<Changes>]) -> Vec<(RecordKind, String)> {
    (changes.iter())
        .flat_map(|changes| &changes.changes)
        .map(|change| {
            let key = change.key();
            (key.kind, key.id)
        })
        .collect()
}

fn received(changes: &mut broadcast::Receiver<Arc<Changes>>) -> Vec<Arc<Changes>> {
    std::iter::from_fn(|| changes.try_recv().ok()).collect()
}

#[tokio::test]
async fn a_change_of_one_space_puts_only_that_spaces_record() {
    let (_temp, manager) = test_support::manager().await;
    let changed = test_support::chat(&manager, "changed", "chat", None, None).await;
    let other = test_support::chat(&manager, "other", "chat", None, None).await;
    manager.view.current().await.unwrap();
    let mut changes = manager.view.changes();
    let status = ProgressChange::Status(Some("Reading the logs".into()));
    let selector = SpaceSelector::id(&changed.id);
    (manager.spaces.set_progress(&*manager, &selector, status))
        .await
        .unwrap();
    manager.view.current().await.unwrap();
    let keys = keys(&received(&mut changes));
    assert_eq!(
        keys,
        [(RecordKind::Space, changed.id.to_string())],
        "{keys:?}"
    );
    assert!(!keys.iter().any(|(_, id)| id.as_str() == other.id.as_str()));
}

#[tokio::test]
async fn the_view_holds_a_write_committed_before_it_is_read() {
    let (_temp, manager) = test_support::manager().await;
    manager.view.current().await.unwrap();
    let chat = test_support::chat(&manager, "new", "chat", None, None).await;
    let thread = test_support::ask(&manager, &chat.id, "Which database?").await;
    let current = manager.view.current().await.unwrap();
    let held = |wanted: &dyn Fn(&Record) -> bool| {
        (current.records.members()).any(|member| wanted(&member.record))
    };
    assert!(held(
        &|record| matches!(record, Record::Space(space) if space.space.id == chat.id)
    ));
    assert!(held(
        &|record| matches!(record, Record::Thread(held) if held.id == thread.id)
    ));
}

#[tokio::test]
async fn a_renamed_space_derives_the_threads_that_name_it_again() {
    let (_temp, manager) = test_support::manager().await;
    let chat = test_support::chat(&manager, "before", "chat", None, None).await;
    let thread = test_support::ask(&manager, &chat.id, "Which database?").await;
    manager.view.current().await.unwrap();
    let mut changes = manager.view.changes();
    let name = shoal_protocol::space_names::SpaceName::from("after".to_owned());
    (manager
        .spaces
        .rename_space(&SpaceSelector::id(&chat.id), &name))
    .await
    .unwrap();
    manager.view.current().await.unwrap();
    let keys = keys(&received(&mut changes));
    let thread_key = (RecordKind::Thread, thread.number.thread().to_string());
    assert!(keys.contains(&thread_key), "{keys:?}");
}

#[tokio::test]
async fn a_listing_holds_a_space_created_before_it_that_the_caller_controls() {
    use crate::daemon::scope::Caller;
    use shoal_daemon_base::callers::reach::Question;

    let (_temp, manager) = test_support::manager().await;
    let own = test_support::chat(&manager, "own", "chat", None, None).await;
    let child = test_support::chat(&manager, "child", "chat", None, Some(&own.id)).await;
    let stranger = test_support::chat(&manager, "stranger", "chat", None, None).await;
    let listed = async |caller: &Caller| -> Vec<_> {
        let spaces = manager
            .shown_spaces(caller, Question::Control)
            .await
            .unwrap();
        spaces.into_iter().map(|space| space.id).collect()
    };
    let everyone = listed(Caller::root()).await;
    assert!(everyone.contains(&stranger.id), "{everyone:?}");
    let scoped = listed(&Caller::of_space(own.id.clone())).await;
    assert_eq!(scoped, [own.id, child.id]);
}

/// A chat whose stopped agent waits in the queue to be restored, so the
/// view's record of it shows the recovery setting.
async fn sleeping_chat(manager: &Arc<crate::daemon::Manager>) -> shoal_protocol::model::Space {
    use crate::state::{ExecutionState, QueueKind};
    use shoal_agents::queue::store::seeds::{QueueEntry, queue_entry};
    use shoal_store::agent_queue::EntryState;

    let chat = test_support::chat(manager, "waiting", "chat", None, None).await;
    let id = chat.id.clone();
    manager
        .store
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_execution(
                tx,
                "stopped",
                &id,
                ExecutionState::Unknown,
            )?;
            queue_entry(
                tx,
                &QueueEntry {
                    space: Some(id),
                    execution: Some("stopped".into()),
                    automatic: true,
                    ..QueueEntry::new("restore", QueueKind::Restore, EntryState::Queued)
                },
            )
        })
        .await
        .unwrap();
    chat
}

/// Turn the recovery setting over, and return what it was.
fn toggle_recovery(manager: &crate::daemon::Manager) -> bool {
    let mut config = crate::config::Config::default();
    let enabled = manager
        .config_state
        .current()
        .machine
        .overload
        .recovery
        .enabled;
    config.machine.overload.recovery.enabled = !enabled;
    manager.config_state.publish(config);
    enabled
}

#[tokio::test]
async fn a_config_reload_changes_sleeping_agents_only_in_the_next_view_snapshot() {
    let (_temp, manager) = test_support::manager().await;
    let chat = sleeping_chat(&manager).await;
    let source = manager.view.source();
    let enabled = toggle_recovery(&manager);

    for (source, expected) in [(source, enabled), (manager.view.source(), !enabled)] {
        let (derived, _) = derived_at(&source, manager.store.state(), None, HashMap::new())
            .await
            .unwrap();
        let asleep = subjects::members(&derived)
            .find_map(|member| match &member.record {
                Record::Space(space) if space.space.id == chat.id => space.space.asleep.as_ref(),
                _ => None,
            })
            .unwrap();
        assert_eq!(asleep.readings, expected);
    }
}

#[tokio::test]
async fn a_refresh_numbers_its_batch_after_the_last_though_the_store_is_unchanged() {
    let (_temp, manager) = test_support::manager().await;
    let chat = sleeping_chat(&manager).await;
    let before = manager.view.current().await.unwrap().sequence;
    let mut changes = manager.view.changes();
    toggle_recovery(&manager);
    manager.view.refresh().await.unwrap();
    let batches = received(&mut changes);
    let numbers: Vec<Sequence> = batches.iter().map(|batch| batch.sequence).collect();
    assert_eq!(numbers, [Sequence::new(before.get() + 1)]);
    assert_eq!(
        keys(&batches),
        [(RecordKind::Space, chat.id.to_string())],
        "{batches:?}"
    );
    let current = manager.view.current().await.unwrap();
    assert_eq!(current.sequence, numbers[0]);
}

#[tokio::test]
async fn a_fresh_derivation_numbers_its_batch_after_the_last_though_the_store_is_unchanged() {
    let (_temp, manager) = test_support::manager().await;
    sleeping_chat(&manager).await;
    let before = manager.view.current().await.unwrap().sequence;
    let stored = manager.store.state().sequence();
    manager.view.applying.lock().await.batches = None;
    let current = manager.view.current().await.unwrap();
    assert_eq!(current.sequence, Sequence::new(before.get() + 1));
    assert_eq!(manager.store.state().sequence(), stored);
}

#[tokio::test]
async fn an_alert_listing_from_the_view_keeps_an_alert_once_read() {
    use crate::daemon::notifications::AlertKind;
    use crate::daemon::scope::Caller;
    use shoal_protocol::protocol::AlertsFor;

    let (_temp, manager) = test_support::manager().await;
    (manager.coordination)
        .notify(&*manager, None, AlertKind::CleanupFailed, "failed")
        .await;
    let kept = manager.shown_alerts().await.unwrap();
    let [(None, alert)] = kept.as_slice() else {
        panic!("one alert to the user: {kept:?}");
    };
    let marked = test_support::marked(&manager, alert.id).await;
    (manager.coordination)
        .mark_alerts_read(
            &*manager,
            Caller::root(),
            vec![marked],
            Default::default(),
            None,
        )
        .await
        .unwrap();
    let listed = async |unread_only| {
        let kept = manager.shown_alerts().await.unwrap();
        let asked = (AlertsFor::User, unread_only, 10);
        let listed =
            manager
                .coordination
                .listed_alerts(&*manager, Caller::root(), asked, None, kept);
        let listed = listed.await.unwrap();
        listed.iter().map(|alert| alert.read).collect::<Vec<_>>()
    };
    assert_eq!(listed(false).await, [true]);
    assert_eq!(listed(true).await, Vec::<bool>::new());
}

#[tokio::test]
async fn an_approval_listing_keeps_decided_requests_in_the_order_they_were_made() {
    use shoal_daemon_base::approval_requests::ApprovalRequestExt;
    use shoal_protocol::approvals::{
        ApprovalRequest, DecisionStatus, HoldSpecification, Specification, Target,
    };
    use shoal_protocol::config::repo::Lifetime;

    let (_temp, manager) = test_support::manager().await;
    let chat = test_support::chat(&manager, "asking", "chat", None, None).await;
    let request = |hold: &str, status| {
        let mut request = ApprovalRequest::new(
            &chat.id,
            Target::Hold(hold.into()),
            hold,
            Specification::Hold(HoldSpecification { hold: hold.into() }),
            Lifetime::Workspace,
            Some("keep it"),
        );
        request.key = hold.into();
        request.status = status;
        request
    };
    // Made in an order that their keys' order is not.
    let (first, second) = (
        request("zebra", DecisionStatus::Approved),
        request("apple", DecisionStatus::Pending),
    );
    (manager.store)
        .write(move |tx| {
            shoal_coordination::test_support::save_request(tx, &first)?;
            shoal_coordination::test_support::save_request(tx, &second)
        })
        .await
        .unwrap();
    let listed = manager.shown_approvals(None).await.unwrap();
    let keys: Vec<&str> = listed.iter().map(|request| request.key.as_str()).collect();
    assert_eq!(keys, ["zebra", "apple"]);
    let of_space = (manager.shown_approvals(Some(&SpaceSelector::id(&chat.id))))
        .await
        .unwrap();
    assert_eq!(of_space.len(), 2);
}

#[tokio::test]
async fn an_alert_listing_keeps_a_space_agents_alert_once_read() {
    use crate::daemon::scope::Caller;
    use shoal_protocol::protocol::{AlertTarget, AlertsFor};

    let (_temp, manager) = test_support::manager().await;
    let chat = test_support::chat(&manager, "told", "chat", None, None).await;
    let to = AlertTarget::Space {
        space: SpaceSelector::id(&chat.id),
    };
    let sent = (manager.coordination)
        .send_alert(
            &*manager,
            Caller::root(),
            to,
            crate::daemon::alerts::Outgoing {
                message: "Rebase onto main".into(),
                written_in: WrittenIn::HERE,
                attachments: Vec::new(),
                wake: false,
            },
        )
        .await
        .unwrap();
    let marked = test_support::marked(&manager, sent.alerts[0]).await;
    (manager.coordination)
        .mark_alerts_read(
            &*manager,
            Caller::root(),
            vec![marked],
            Default::default(),
            None,
        )
        .await
        .unwrap();
    let kept = manager.shown_alerts().await.unwrap();
    let asked = (
        AlertsFor::Space {
            space: SpaceSelector::id(&chat.id),
        },
        false,
        10,
    );
    let listed = manager
        .coordination
        .listed_alerts(&*manager, Caller::root(), asked, None, kept);
    let read: Vec<bool> = listed
        .await
        .unwrap()
        .iter()
        .map(|alert| alert.read)
        .collect();
    assert_eq!(read, [true]);
}

#[tokio::test]
async fn absorbing_a_space_that_unlinked_a_thread_derives_the_absorber_s_number_for_it() {
    use crate::daemon::scope::Caller;

    let (_temp, manager) = test_support::manager().await;
    let opener = test_support::chat(&manager, "opener", "chat", None, None).await;
    let invitee = test_support::chat(&manager, "invitee", "chat", None, None).await;
    let absorber = test_support::chat(&manager, "absorber", "chat", None, None).await;
    let thread = test_support::ask(&manager, &opener.id, "Which database?").await;
    let selector = SpaceSelector::id(&invitee.id);
    for linked in [true, false] {
        (manager.coordination)
            .link_thread(&*manager, Caller::root(), &selector, thread.number, linked)
            .await
            .unwrap();
    }
    manager.view.current().await.unwrap();
    (manager.coordination)
        .move_open_threads(&*manager, &invitee.id, &absorber.id, Default::default())
        .await
        .unwrap();
    let current = manager.view.current().await.unwrap();
    let numbered = (current.records.members()).find_map(|member| match &member.record {
        Record::Thread(held) if held.id == thread.id => Some(held.numbers.clone()),
        _ => None,
    });
    let numbered = numbered.unwrap();
    assert!(
        numbered.iter().any(|party| party.space_id == absorber.id),
        "{numbered:?}"
    );
}

#[tokio::test]
async fn a_worktree_s_new_writer_shows_in_the_records_stacked_below_and_on_it() {
    use crate::model::{Access, WrittenWorktree};
    use shoal_ids::space_ids::SpaceId;

    let (temp, manager) = test_support::manager().await;
    let checkout = test_support::repository(temp.path(), "repo");
    let repo = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let mut stack = Vec::new();
    for (name, base) in [("lower", None), ("upper", Some("lower".to_owned()))] {
        let created = manager.create_workspace(&repo.id, name.into(), base, None, None);
        stack.push(created.await.unwrap());
    }
    let writer = test_support::chat(&manager, "writer", "chat", Some(&repo), None).await;
    manager.view.current().await.unwrap();
    for workspace in &stack {
        let worktree = &workspace.repository.worktree.id;
        (manager.spaces)
            .set_worktree_access(&*manager, &writer.id, worktree, Access::Write, None)
            .await
            .unwrap();
    }

    let current = manager.view.current().await.unwrap();

    let shown = |id: &SpaceId| -> Vec<WrittenWorktree> {
        let space = (current.records.members()).find_map(|member| match &member.record {
            Record::Space(record) if record.space.id == *id => Some(&record.space),
            _ => None,
        });
        let worktree = space.unwrap().worktree().unwrap();
        (worktree.base_worktree.iter())
            .chain(&worktree.stacked_worktrees)
            .cloned()
            .collect()
    };
    for workspace in &stack {
        let [other] = &shown(&workspace.id)[..] else {
            panic!("{} shows the other of the stack", workspace.name)
        };
        let writes = other.writers.iter().any(|shown| shown.id == writer.id);
        assert!(writes, "{other:?}");
    }
}

#[tokio::test]
async fn a_running_agent_s_record_names_its_turn_and_the_thread_it_works_for_as_numbered() {
    use shoal_ids::space_ids::SpaceNumber;
    use shoal_protocol::threads::{ThreadKind, ThreadNumber, ThreadOpening};

    let (temp, manager) = test_support::manager().await;
    let checkout = test_support::repository(temp.path(), "repo");
    let repository = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = (manager.create_workspace(&repository.id, "fix".into(), None, None, None))
        .await
        .unwrap();
    test_support::track_agent(&manager, &workspace).await;
    let _process = test_support::agent_process(&manager, &workspace.id).await;
    let own = SpaceSelector::id(&workspace.id);
    let root = crate::daemon::scope::Caller::root();
    let opened = manager.coordination.open_thread(
        &*manager,
        root,
        ThreadOpening::named("Rebase"),
        Some(ThreadKind::Request),
        Some(&own),
        &WrittenIn::HERE,
    );
    let number = opened.await.unwrap().number;
    (manager.coordination)
        .switch_thread(&*manager, root, &own, Some(ThreadNumber::Full(number)))
        .await
        .unwrap();

    let agent = |current: &Current| {
        (current.records.members())
            .find_map(|member| match &member.record {
                Record::Space(space) if space.space.id == workspace.id => space.agent.clone(),
                _ => None,
            })
            .unwrap()
    };
    let before = agent(&manager.view.current().await.unwrap());
    let renumbered = SpaceNumber::new(9);
    let id = workspace.id.clone();
    (manager.store)
        .write(move |tx| shoal_coordination::threads::number_space(tx, &id, renumbered))
        .await
        .unwrap();
    let after = agent(&manager.view.current().await.unwrap());

    assert_eq!(
        (before.turn, before.thread),
        (Some(1), Some(number)),
        "{before:?}"
    );
    assert_eq!(
        after.thread.map(|thread| thread.space),
        Some(renumbered),
        "{after:?}"
    );
}
