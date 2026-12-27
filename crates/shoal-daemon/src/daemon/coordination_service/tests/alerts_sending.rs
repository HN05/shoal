use crate::daemon::alerts::AlertKind;
use crate::daemon::scope::Caller;
use crate::{
    daemon::{
        Manager,
        test_support::{away_on_offline_machine, caller_in, held_calls, manager, repository},
    },
    model::Workspace,
    protocol::{AlertTarget, AlertsFor},
};
use shoal_coordination::alerts::*;
use shoal_protocol::files::NewFile;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::space_names::SpaceSelector;

/// A parent workspace, a child below it and a sibling beside it.
async fn tree(temp: &tempfile::TempDir, manager: &Manager) -> (Workspace, Workspace, Workspace) {
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let sibling = manager
        .create_workspace(&repo.id, "sibling".into(), None, None, None)
        .await
        .unwrap();
    (parent, child, sibling)
}

/// Send `text` from `from`, a space or the user, down to `to`.
async fn send(manager: &Manager, from: Option<&Workspace>, to: &Workspace, text: &str) -> i64 {
    let caller = from.map_or_else(
        || Caller::root().clone(),
        |from| caller_in(&SpaceSelector::id(&from.id)),
    );
    let to = AlertTarget::Space {
        space: SpaceSelector::id(&to.id),
    };
    let sent = manager.coordination.send_alert(
        manager,
        &caller,
        to,
        crate::daemon::alerts::Outgoing {
            message: text.into(),
            written_in: WrittenIn::HERE,
            attachments: Vec::new(),
            wake: false,
        },
    );
    sent.await.unwrap().alerts[0]
}

#[tokio::test]
async fn an_alert_names_its_sender_who_alone_withdraws_it_until_read() {
    let (temp, manager) = manager().await;
    let (parent, child, sibling) = tree(&temp, &manager).await;
    let from_user = send(&manager, None, &child, "Rebase onto main").await;
    let from_parent = send(&manager, Some(&parent), &child, "Stop the dev server").await;
    let unread = manager
        .agents
        .unread_messages(&child.id)
        .await
        .unwrap()
        .alerts;
    let senders: Vec<_> = (unread.iter())
        .map(|alert| (alert.sender, alert.space_id.as_ref()))
        .collect();
    assert_eq!(
        senders,
        [(Sender::User, None), (Sender::Space, Some(&parent.id))]
    );
    // Only the sender withdraws: the user's alert, not the parent's.
    let as_sibling = caller_in(&SpaceSelector::id(&sibling.id));
    for (caller, id) in [(&as_sibling, from_parent), (Caller::root(), from_parent)] {
        assert!(
            manager
                .coordination
                .withdraw_alert(&*manager, caller, None, id, None)
                .await
                .is_err()
        );
    }
    // Naming the space it went to finds it there alone.
    let (to_child, to_sibling) = (SpaceSelector::id(&child.id), SpaceSelector::id(&sibling.id));
    let withdrawn = manager.coordination.withdraw_alert(
        &*manager,
        Caller::root(),
        Some(&to_sibling),
        from_user,
        None,
    );
    assert!(withdrawn.await.is_err());
    let as_parent = caller_in(&SpaceSelector::id(&parent.id));
    (manager.coordination.withdraw_alert(
        &*manager,
        Caller::root(),
        Some(&to_child),
        from_user,
        None,
    ))
    .await
    .unwrap();
    // Once read, it stays.
    let read = crate::daemon::test_support::marked(&manager, from_parent).await;
    (manager.coordination.mark_alerts_read(
        &*manager,
        Caller::root(),
        vec![read],
        Default::default(),
        None,
    ))
    .await
    .unwrap();
    assert!(
        manager
            .coordination
            .withdraw_alert(&*manager, &as_parent, None, from_parent, None)
            .await
            .is_err()
    );
    let left = manager
        .coordination
        .alerts_for(
            &*manager,
            Caller::root(),
            AlertsFor::Space {
                space: SpaceSelector::id(&child.id),
            },
            false,
            50,
        )
        .await
        .unwrap();
    assert_eq!(
        left.iter()
            .map(|alert| (alert.id, alert.read))
            .collect::<Vec<_>>(),
        [(from_parent, true)]
    );
}

/// Send `text` from the user to each of `members`, as one alert.
async fn send_to_set(manager: &Manager, members: &[SpaceSelector], text: &str) -> Sent {
    let to = AlertTarget::Spaces {
        spaces: members.to_vec(),
    };
    let outgoing = crate::daemon::alerts::Outgoing::text(text.into());
    let sent = (manager.coordination).send_alert(manager, Caller::root(), to, outgoing);
    sent.await.unwrap()
}

/// The numbers of the alerts of `space`, each with whether it was read.
async fn alerts_of(manager: &Manager, space: &SpaceSelector) -> Vec<(i64, bool)> {
    let to = AlertsFor::Space {
        space: space.clone(),
    };
    let alerts = (manager.coordination).alerts_for(manager, Caller::root(), to, false, 50);
    (alerts.await.unwrap().iter())
        .map(|alert| (alert.id, alert.read))
        .collect()
}

#[tokio::test]
async fn each_member_of_a_set_reads_its_one_alert_on_its_own_and_withdrawal_spares_who_read_it() {
    let (temp, manager) = manager().await;
    let (parent, child, sibling) = tree(&temp, &manager).await;
    let [to_parent, to_child, to_sibling] =
        [&parent, &child, &sibling].map(|space| SpaceSelector::id(&space.id));
    // An identical alert that one member already has gives way to the set's.
    send(&manager, None, &child, "Rebase onto main").await;
    let members = [to_parent.clone(), to_child.clone(), to_sibling.clone()];
    let sent = send_to_set(&manager, &members, "Rebase onto main").await;
    let [number] = sent.alerts[..] else {
        panic!("{sent:?}");
    };
    assert_eq!(sent.reached.without_agent.len(), 3, "{sent:?}");
    for member in &members {
        assert_eq!(alerts_of(&manager, member).await, [(number, false)]);
    }

    read(&manager, &child, number).await;
    assert_eq!(alerts_of(&manager, &to_child).await, [(number, true)]);
    assert_eq!(alerts_of(&manager, &to_parent).await, [(number, false)]);

    let withdraw =
        || (manager.coordination).withdraw_alert(&*manager, Caller::root(), None, number, None);
    let withdrawn = withdraw().await.unwrap();
    let ids = |spaces: &[shoal_protocol::alerts::AlertRecipient]| {
        let ids = spaces.iter().map(|space| space.id.clone());
        std::collections::BTreeSet::from_iter(ids)
    };
    assert_eq!(
        ids(&withdrawn.taken.spaces),
        std::collections::BTreeSet::from([parent.id.clone(), sibling.id.clone()])
    );
    assert_eq!(
        ids(&withdrawn.taken.read_by),
        std::collections::BTreeSet::from([child.id.clone()])
    );
    assert!(alerts_of(&manager, &to_parent).await.is_empty());
    assert!(alerts_of(&manager, &to_sibling).await.is_empty());
    assert_eq!(alerts_of(&manager, &to_child).await, [(number, true)]);
    let again = withdraw().await.unwrap_err().to_string();
    assert!(again.contains("already read"), "{again}");
}

#[tokio::test]
async fn a_set_nobody_of_which_takes_the_alert_leaves_none() {
    let (_temp, manager) = manager().await;
    let sent = send_to_set(
        &manager,
        &[SpaceSelector::id(&"gone".into())],
        "Rebase onto main",
    )
    .await;
    assert!(sent.alerts.is_empty() && !sent.reached.any(), "{sent:?}");
    assert_eq!(sent.reached.missing.len(), 1);
}

#[tokio::test]
async fn an_offline_machine_s_copy_and_its_withdrawal_wait_at_the_hub_in_order() {
    let (temp, manager) = manager().await;
    let (_, child, _) = tree(&temp, &manager).await;
    away_on_offline_machine(&manager, None).await;
    (manager.store)
        .write(|tx| {
            shoal_daemon_base::alerts::numbering::seed(tx, 0, 0, &[7]);
            Ok(())
        })
        .await
        .unwrap();
    let members = [
        SpaceSelector::id(&child.id),
        SpaceSelector::Number(90.into()),
    ];
    let sent = send_to_set(&manager, &members, "Rebase onto main").await;
    let [number] = sent.alerts[..] else {
        panic!("{sent:?}");
    };
    assert_eq!(
        crate::daemon::test_support::names(&sent.reached.on_start),
        ["away"]
    );
    assert_eq!(
        alerts_of(&manager, &SpaceSelector::id(&child.id)).await,
        [(number, false)]
    );
    let withdrawn = (manager.coordination)
        .withdraw_alert(&*manager, Caller::root(), None, number, None)
        .await
        .unwrap();
    assert_eq!(withdrawn.taken.spaces.len(), 1, "{withdrawn:?}");
    let waiting: Vec<_> = (withdrawn.waiting.iter())
        .map(|machine| machine.name.as_str())
        .collect();
    assert_eq!(waiting, ["desk"]);
    let held = held_calls(&manager).await;
    let [copy, withdrawal] = held.as_slice() else {
        panic!("the hub holds {held:?}");
    };
    assert!(
        copy.contains("send_copy") && copy.contains("Rebase onto main"),
        "{copy}"
    );
    assert!(withdrawal.contains("withdraw_copy"), "{withdrawal}");
}

/// Read the alert `number` as the agent of `space` does.
async fn read(manager: &Manager, space: &Workspace, number: i64) {
    let alert = crate::daemon::test_support::marked(manager, number).await;
    let on = shoal_protocol::alerts::MarkedOn::Listed(shoal_protocol::alerts::ListedOn {
        space: space.id.clone(),
        machine: None,
    });
    (manager.coordination.mark_alerts_read(
        manager,
        Caller::root(),
        vec![alert],
        Default::default(),
        Some(on),
    ))
    .await
    .unwrap();
}

#[tokio::test]
async fn a_machine_returns_a_copy_once_each_member_there_read_it() {
    use shoal_daemon_base::alerts::{at_place, get, reporting, sharing};
    let (temp, manager) = manager().await;
    let (parent, child, _) = tree(&temp, &manager).await;
    away_on_offline_machine(&manager, None).await;
    let copy = shoal_protocol::alerts::AlertCopy {
        number: 70,
        delivery: "desk:1".into(),
        owner: "desk".into(),
    };
    let members = vec![parent.id.clone(), child.id.clone()];
    let outgoing = crate::daemon::alerts::Outgoing::text("Rebase onto main".into());
    let sent = (manager.coordination)
        .keep_copy(&*manager, Caller::root(), copy, members, outgoing)
        .await
        .unwrap();
    assert_eq!(sent.reached.without_agent.len(), 2, "{sent:?}");
    let place = get(&manager.store.state(), 70).unwrap().seq;

    let mut changed = (manager.store).watch_records(reporting::interests());
    let returned = async {
        for member in [&parent, &child] {
            assert!(held_calls(&manager).await.is_empty());
            read(&manager, member, 70).await;
        }
        loop {
            let state = manager.store.state();
            if !sharing::holds_number(&state, at_place(&state, place).unwrap()) {
                break;
            }
            changed.changed().await;
        }
    };
    tokio::select! {
        () = manager.coordination.keep_returning_copies(&*manager) => unreachable!(),
        () = returned => {}
    }
    let held = held_calls(&manager).await;
    let [call] = held.as_slice() else {
        panic!("the hub holds {held:?}");
    };
    for part in [
        "return_copy",
        "desk:1",
        parent.id.as_str(),
        child.id.as_str(),
    ] {
        assert!(call.contains(part), "{call}");
    }
}

#[tokio::test]
async fn an_alert_whose_copies_were_read_needs_no_machine_to_withdraw_it() {
    let (temp, manager) = manager().await;
    let (_, child, _) = tree(&temp, &manager).await;
    away_on_offline_machine(&manager, None).await;
    let numbers = |tx: &shoal_store::Write<'_>| {
        shoal_daemon_base::alerts::numbering::seed(tx, 0, 0, &[7]);
        Ok(())
    };
    manager.store.write(numbers).await.unwrap();
    let members = [
        SpaceSelector::id(&child.id),
        SpaceSelector::Number(90.into()),
    ];
    let sent = send_to_set(&manager, &members, "Rebase onto main").await;
    assert_eq!(sent.alerts, [7], "{sent:?}");
    let delivery = {
        let state = manager.store.state();
        let kept = shoal_daemon_base::alerts::get(&state, 7).unwrap();
        kept.sent_elsewhere().unwrap().0.clone()
    };
    let away = shoal_protocol::alerts::AlertRecipient {
        number: Some(90.into()),
        id: "away".into(),
        name: Some("away".into()),
    };
    let returned = |caller: Caller| {
        let (delivery, away) = (delivery.clone(), away.clone());
        let coordination = &manager.coordination;
        async move {
            (coordination.take_returned_copy(&caller, delivery, "desk".into(), vec![away])).await
        }
    };
    let own = caller_in(&SpaceSelector::id(&child.id));
    assert!(returned(own).await.is_err());
    returned(Caller::root().clone()).await.unwrap();

    let withdrawn = (manager.coordination)
        .withdraw_alert(&*manager, Caller::root(), None, 7, None)
        .await
        .unwrap();
    assert!(withdrawn.waiting.is_empty(), "{withdrawn:?}");
    assert_eq!(withdrawn.taken.read_by, [away]);
    assert_eq!(withdrawn.taken.spaces.len(), 1, "{withdrawn:?}");
    let again = (manager.coordination)
        .withdraw_alert(&*manager, Caller::root(), None, 7, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(again.contains("already read"), "{again}");
}

/// Send an alert to a set whose only member is on "desk", which then leaves
/// the network with the alert unread. Returns the alert's number.
async fn unread_on_a_departed_machine(manager: &Manager) -> i64 {
    away_on_offline_machine(manager, None).await;
    let numbers = |tx: &shoal_store::Write<'_>| {
        shoal_daemon_base::alerts::numbering::seed(tx, 0, 0, &[7]);
        Ok(())
    };
    manager.store.write(numbers).await.unwrap();
    let sent = send_to_set(
        manager,
        &[SpaceSelector::Number(90.into())],
        "Rebase onto main",
    )
    .await;
    assert_eq!(sent.alerts, [7], "{sent:?}");
    (manager.hub.revoke_hub_member(manager, "desk".into()))
        .await
        .unwrap();
    7
}

#[tokio::test]
async fn withdrawing_an_alert_lets_go_of_a_machine_that_left_the_network() {
    let (_temp, manager) = manager().await;
    let number = unread_on_a_departed_machine(&manager).await;
    let refused = (manager.coordination)
        .withdraw_alert(&*manager, Caller::root(), None, number, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("left the network"), "{refused}");
    let state = manager.store.state();
    let kept = shoal_daemon_base::alerts::get(&state, number);
    assert!(kept.is_none(), "{kept:?}");
}

#[tokio::test]
async fn an_alert_nobody_withdraws_lets_go_of_a_machine_that_left_the_network() {
    use shoal_daemon_base::alerts::{get, reporting};
    let (_temp, manager) = manager().await;
    let number = unread_on_a_departed_machine(&manager).await;
    let mut changed = (manager.store).watch_records(reporting::interests());
    let released = async {
        while get(&manager.store.state(), number).is_some() {
            changed.changed().await;
        }
    };
    tokio::select! {
        () = manager.coordination.keep_releasing_departed(&*manager) => unreachable!(),
        () = released => {}
    }
}

#[tokio::test]
async fn a_scoped_caller_reads_and_marks_only_the_alerts_its_scope_reaches() {
    let (temp, manager) = manager().await;
    let (parent, child, sibling) = tree(&temp, &manager).await;
    let below = send(&manager, None, &child, "below").await;
    let beside = send(&manager, None, &sibling, "beside").await;
    (manager
        .coordination
        .notify(&*manager, None, AlertKind::ResourceBusy, "pool busy"))
    .await;
    let as_parent = caller_in(&SpaceSelector::id(&parent.id));
    let every = manager
        .coordination
        .alerts_for(&*manager, &as_parent, AlertsFor::Every, false, 50)
        .await
        .unwrap();
    // The user's alerts take the `notifications` permission, which a
    // workspace's agent lacks by default.
    assert_eq!(
        every.iter().map(|alert| alert.id).collect::<Vec<_>>(),
        [below]
    );
    let user = manager
        .coordination
        .alerts_for(&*manager, Caller::root(), AlertsFor::Every, false, 50)
        .await
        .unwrap();
    assert_eq!(user.len(), 3);
    let beside = crate::daemon::test_support::marked(&manager, beside).await;
    let below = crate::daemon::test_support::marked(&manager, below).await;
    assert!(
        (manager.coordination.mark_alerts_read(
            &*manager,
            &as_parent,
            vec![beside],
            Default::default(),
            None
        ))
        .await
        .is_err()
    );
    // A listing here of a space no longer here showed it: nothing here is
    // read, and the refusal names no absent space to follow elsewhere.
    let gone = shoal_protocol::alerts::MarkedOn::Listed(shoal_protocol::alerts::ListedOn {
        space: "gone".to_owned().into(),
        machine: None,
    });
    let listed_elsewhere = manager.coordination.mark_alerts_read(
        &*manager,
        &as_parent,
        vec![below],
        Default::default(),
        Some(gone),
    );
    let refused = listed_elsewhere.await.unwrap_err();
    assert_eq!(crate::refusal::Refusal::absent_space(&refused), None);
    assert!(
        !(manager.agents.unread_messages(&child.id).await.unwrap())
            .alerts
            .is_empty()
    );
    (manager.coordination.mark_alerts_read(
        &*manager,
        &as_parent,
        vec![below],
        Default::default(),
        None,
    ))
    .await
    .unwrap();
    assert!(
        manager
            .agents
            .unread_messages(&child.id)
            .await
            .unwrap()
            .alerts
            .is_empty()
    );
}

#[tokio::test]
async fn files_alone_go_up_as_an_alert_and_text_alone_must_not_be_empty() {
    let (temp, manager) = manager().await;
    let (parent, child, _) = tree(&temp, &manager).await;
    // Both run agents, so the child's alert goes to its coordinator.
    for space in [&parent, &child] {
        let working = crate::state::AgentState::Working;
        (manager.agents.set_agent_state(
            &*manager,
            &SpaceSelector::id(&space.id),
            working,
            None,
            None,
        ))
        .await
        .unwrap();
    }
    let file = temp.path().join("report.txt");
    std::fs::write(&file, "findings").unwrap();
    let as_child = caller_in(&SpaceSelector::id(&child.id));
    let up = |attachments: Vec<NewFile>| {
        manager.coordination.send_alert(
            &*manager,
            &as_child,
            AlertTarget::Up,
            crate::daemon::alerts::Outgoing {
                attachments,
                ..crate::daemon::alerts::Outgoing::text(String::new())
            },
        )
    };
    assert!(up(Vec::new()).await.is_err());
    let sent = up(vec![file.clone().into()]).await.unwrap();
    let unread = manager
        .agents
        .unread_messages(&parent.id)
        .await
        .unwrap()
        .alerts;
    let [alert] = unread.as_slice() else {
        panic!("{unread:?}");
    };
    assert_eq!((alert.id, alert.message.as_str()), (sent.alerts[0], ""));
    let attachments = alert.attachments();
    let [copy] = attachments.as_slice() else {
        panic!("{alert:?}");
    };
    assert_eq!(std::fs::read_to_string(copy).unwrap(), "findings");
}

/// Ready and completion marks and a blocker each tell the coordinator.
#[tokio::test]
async fn a_job_step_tells_no_coordinator_by_marking_its_space() {
    use crate::protocol::{AgentMethod, AssignmentMethod, Operation};
    use shoal_protocol::progress::{Blocker, ProgressChange};
    let (temp, manager) = manager().await;
    let (_, job, sibling) = tree(&temp, &manager).await;
    let below = job.id.clone();
    (manager.store)
        .write(move |tx| {
            let system = shoal_ids::space_ids::SpaceId::system();
            shoal_store::test_support::seeds::parent(tx, &below, &system)
        })
        .await
        .unwrap();
    let (space, step) = (SpaceSelector::id(&job.id), Caller::of_space(job.id.clone()));
    let blocked = ProgressChange::AddBlocker {
        blocker: Blocker::Space(sibling.id.to_string()),
        step: None,
        reason: "Merge me".into(),
    };
    let marks: [Operation; 3] = [
        AssignmentMethod::MarkReady {
            space: space.clone(),
            selection: Default::default(),
        }
        .into(),
        AssignmentMethod::MarkDone {
            space: space.clone(),
            done: Default::default(),
        }
        .into(),
        AgentMethod::SetProgress {
            space,
            change: blocked,
        }
        .into(),
    ];
    let server = crate::daemon::tests::server(manager.clone());
    for mark in marks {
        let marked = crate::daemon::requests::handle(&server, mark, &step, None).await;
        let refused = marked.err().unwrap().to_string();
        assert!(refused.contains("machine's own work"), "{refused}");
    }
    assert_eq!(manager.notifications.unread().await.unwrap(), 0);
}
