use crate::daemon::alerts::AlertKind;
use crate::daemon::scope::Caller;
use crate::{
    daemon::{
        Manager,
        test_support::{caller_in, manager, repository},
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
