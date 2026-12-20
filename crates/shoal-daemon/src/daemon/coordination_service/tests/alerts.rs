use crate::daemon::scope::Access;
use crate::daemon::scope::Caller;
use crate::daemon::test_support::{away_on_offline_machine, held_calls, manager};
use crate::daemon::workspace_files::{FileSource, NewFile};
use shoal_coordination::alerts::*;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::{alerts::ShownAlert, hub::routing::Queued, space_names::SpaceSelector};
use shoal_selectors::Selector;

#[tokio::test]
async fn agent_messages_are_validated_collapsed_and_confined_to_their_workspace() {
    use crate::{
        daemon::{
            scope::{self, Caller},
            test_support::repository,
        },
        protocol::AlertMethod,
    };
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "sender".into(), None, None, None)
        .await
        .unwrap();
    for invalid in ["", "  ", "two\nlines", "bell\x07", &"x".repeat(513)] {
        assert!(
            manager
                .coordination
                .send_alert(
                    &*manager,
                    &crate::daemon::test_support::caller_in(&SpaceSelector::id(&workspace.id)),
                    crate::protocol::AlertTarget::Up,
                    crate::daemon::alerts::Outgoing::text(invalid.into()),
                )
                .await
                .is_err(),
            "{invalid:?}"
        );
    }
    for _ in 0..2 {
        manager
            .coordination
            .send_alert(
                &*manager,
                &crate::daemon::test_support::caller_in(&SpaceSelector::id(&workspace.id)),
                crate::protocol::AlertTarget::Up,
                crate::daemon::alerts::Outgoing::text("PR #12 is ready to merge".into()),
            )
            .await
            .unwrap();
    }
    let unread = manager.notifications.list(true, 50).await.unwrap();
    assert_eq!(unread.len(), 1);
    assert_eq!(unread[0].space.as_deref(), Some("sender"));
    assert_eq!(unread[0].kind, AlertKind::Message);
    assert_eq!(unread[0].message, "PR #12 is ready to merge");
    manager
        .agents
        .executions()
        .issue_scope(
            "scope".into(),
            Caller {
                space_id: workspace.id.clone(),
                execution: None,
                granted: None,
                access: Access::Full,
                vouched: None,
                device: None,
            },
        )
        .await;
    // A process sends alerts up and withdraws the ones it sent; the daemon
    // tells which by its scope.
    for mut method in [
        AlertMethod::SendAlert {
            from: None,
            to: crate::protocol::AlertTarget::Up,
            message: "hello".into(),
            attachments: Vec::new(),
            written_in: WrittenIn::HERE,
            wake: false,
        },
        AlertMethod::WithdrawAlert {
            id: 1,
            shown: None,
            space: None,
            from: None,
        },
    ] {
        assert!(
            scope::authorize(&manager, Some(&"scope".into()), &mut method)
                .await
                .is_ok()
        );
    }
    for mut method in [
        AlertMethod::ListAlerts {
            recorded_on: None,
            to: crate::protocol::AlertsFor::User,
            unread_only: true,
            limit: 50,
        },
        AlertMethod::ClearAlerts,
    ] {
        assert!(
            scope::authorize(&manager, Some(&"scope".into()), &mut method)
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn senders_withdraw_their_own_messages_until_shown() {
    use crate::daemon::test_support::repository;
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let sender = manager
        .create_workspace(&repo.id, "sender".into(), None, None, None)
        .await
        .unwrap();
    let other = manager
        .create_workspace(&repo.id, "other".into(), None, None, None)
        .await
        .unwrap();
    let send = async |message: &str| {
        manager
            .coordination
            .send_alert(
                &*manager,
                &crate::daemon::test_support::caller_in(&SpaceSelector::id(&sender.id)),
                crate::protocol::AlertTarget::Up,
                crate::daemon::alerts::Outgoing::text(message.into()),
            )
            .await
            .unwrap()
            .alerts[0]
    };
    let sent = send("PR #12 is ready to merge").await;
    // A repeat collapses into the same notification.
    assert_eq!(send("PR #12 is ready to merge").await, sent);
    manager
        .coordination
        .notify(
            &*manager,
            Some(&"sender".into()),
            AlertKind::ResourceBusy,
            "pool busy",
        )
        .await;
    let busy = manager.notifications.list(true, 50).await.unwrap()[1].id;
    for (workspace, id) in [(&other.id, sent), (&sender.id, busy)] {
        assert!(
            manager
                .coordination
                .withdraw_alert(
                    &*manager,
                    &crate::daemon::test_support::caller_in(&SpaceSelector::id(workspace)),
                    None,
                    id,
                    None
                )
                .await
                .is_err()
        );
    }

    // A list that showed another alert by this number, as one a hub gave
    // it before, withdraws nothing: here at another place, nor at the same
    // place on another machine, which numbers its own places.
    let caller = crate::daemon::test_support::caller_in(&SpaceSelector::id(&sender.id));
    let place = crate::daemon::test_support::marked(&manager, sent)
        .await
        .seq;
    let shown_as = |seq, machine: Option<&str>| ShownAlert {
        seq,
        machine: machine.map(|machine| machine.to_owned().into()),
        space: None,
    };
    for stale in [shown_as(place + 1, None), shown_as(place, Some("desk"))] {
        let withdrawn = manager
            .coordination
            .withdraw_alert(&*manager, &caller, None, sent, Some(stale))
            .await;
        assert!(withdrawn.is_err());
    }
    let withdrawn = manager
        .coordination
        .withdraw_alert(&*manager, &caller, None, sent, Some(shown_as(place, None)))
        .await
        .unwrap();
    assert_eq!(withdrawn.message, "PR #12 is ready to merge");
    let unread = manager.notifications.list(true, 50).await.unwrap();
    assert_eq!(unread.len(), 1);
    assert_eq!(unread[0].id, busy);

    let shown = send("PR #13 is ready to merge").await;
    let read = crate::daemon::test_support::marked(&manager, shown).await;
    manager.notifications.mark_read(vec![read]).await.unwrap();
    assert!(
        manager
            .coordination
            .withdraw_alert(
                &*manager,
                &crate::daemon::test_support::caller_in(&SpaceSelector::id(&sender.id)),
                None,
                shown,
                None
            )
            .await
            .is_err()
    );

    // The sender keeps its messages across a rename, and a later
    // workspace taking its name gets none of them.
    let unread = send("PR #14 is ready to merge").await;
    let renamed = manager
        .spaces
        .rename_branch(&*manager, &SpaceSelector::id(&sender.id), "renamed", None)
        .await
        .unwrap();
    // The renamed workspace keeps its directory, so the new one needs another.
    let path = Some(temp.path().join("successor"));
    let successor = manager
        .create_workspace(&repo.id, "sender".into(), None, None, path)
        .await
        .unwrap();
    // The same message from it is its own, not collapsed into the earlier one.
    let own = manager
        .coordination
        .send_alert(
            &*manager,
            &crate::daemon::test_support::caller_in(&SpaceSelector::id(&successor.id)),
            crate::protocol::AlertTarget::Up,
            crate::daemon::alerts::Outgoing::text("PR #14 is ready to merge".into()),
        )
        .await
        .unwrap()
        .alerts[0];
    assert_ne!(own, unread);
    assert!(
        manager
            .coordination
            .withdraw_alert(
                &*manager,
                &crate::daemon::test_support::caller_in(&SpaceSelector::id(&successor.id)),
                None,
                unread,
                None
            )
            .await
            .is_err()
    );
    manager
        .coordination
        .withdraw_alert(
            &*manager,
            &crate::daemon::test_support::caller_in(&SpaceSelector::id(&renamed.id)),
            None,
            unread,
            None,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn a_message_stays_its_sender_s_through_a_rename_while_it_is_recorded() {
    use crate::daemon::test_support::repository;
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let sender = manager
        .create_workspace(&repo.id, "sender".into(), None, None, None)
        .await
        .unwrap();
    // The sender is resolved, then renamed and its name taken before
    // the message is recorded.
    let about = About::space(&sender.name, &sender.id);
    manager
        .spaces
        .rename_branch(&*manager, &SpaceSelector::id(&sender.id), "renamed", None)
        .await
        .unwrap();
    let path = Some(temp.path().join("successor"));
    let successor = manager
        .create_workspace(&repo.id, "sender".into(), None, None, path)
        .await
        .unwrap();
    let id = manager
        .coordination
        .record_sent(
            &*manager,
            crate::daemon::alerts::sent_alert(about, "ready".into(), &[]),
        )
        .await
        .unwrap()
        .alerts[0];
    assert!(
        manager
            .coordination
            .withdraw_alert(
                &*manager,
                &crate::daemon::test_support::caller_in(&SpaceSelector::id(&successor.id)),
                None,
                id,
                None
            )
            .await
            .is_err()
    );
    manager
        .coordination
        .withdraw_alert(
            &*manager,
            &crate::daemon::test_support::caller_in(&SpaceSelector::id(&sender.id)),
            None,
            id,
            None,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn files_sent_with_a_message_are_listed_with_it_after_removal_too() {
    use crate::{daemon::test_support::repository, state::AgentState};
    let (temp, manager) = manager().await;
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
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let shot = temp.path().join("layout.png");
    std::fs::write(&shot, "png").unwrap();
    let attach = || {
        vec![NewFile {
            path: shot.clone(),
            title: Some("Layout".into()),
        }]
    };
    for _ in 0..2 {
        manager
            .coordination
            .send_alert(
                &*manager,
                &crate::daemon::test_support::caller_in(&SpaceSelector::id(&child.id)),
                crate::protocol::AlertTarget::Up,
                crate::daemon::alerts::Outgoing {
                    message: "Which layout?".into(),
                    written_in: WrittenIn::HERE,
                    attachments: attach(),
                    wake: false,
                },
            )
            .await
            .unwrap();
    }
    // Sending the same files again collapses with the unread message.
    let unread = manager.notifications.list(true, 50).await.unwrap();
    let [sent] = unread.as_slice() else {
        panic!("{unread:?}");
    };
    let [file] = sent.files.as_slice() else {
        panic!("{sent:?}");
    };
    assert_eq!(
        (file.name.as_str(), file.title.as_deref()),
        ("layout.png", Some("Layout"))
    );
    assert_eq!(
        std::fs::read_to_string(file.path().unwrap()).unwrap(),
        "png"
    );
    let attached = manager
        .spaces
        .attached_files(&SpaceSelector::id(&child.id))
        .await
        .unwrap();
    assert_eq!(
        attached
            .iter()
            .map(|f| (f.id, f.source))
            .collect::<Vec<_>>(),
        [(file.id, FileSource::Alert)]
    );

    // A coordinating agent receives the files with the message.
    manager
        .agents
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&child.id),
            AgentState::Working,
            None,
            None,
        )
        .await
        .unwrap();
    manager
        .agents
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&parent.id),
            AgentState::Working,
            None,
            None,
        )
        .await
        .unwrap();
    let sent = manager
        .coordination
        .send_alert(
            &*manager,
            &crate::daemon::test_support::caller_in(&SpaceSelector::id(&child.id)),
            crate::protocol::AlertTarget::Up,
            crate::daemon::alerts::Outgoing {
                message: "Done".into(),
                written_in: WrittenIn::HERE,
                attachments: attach(),
                wake: false,
            },
        )
        .await
        .unwrap();
    assert!(!sent.user);
    let received = manager
        .agents
        .agent_messages(&*manager, &SpaceSelector::id(&parent.id))
        .await
        .unwrap();
    let [message] = received.as_slice() else {
        panic!("{received:?}");
    };
    assert_eq!(
        message.text(),
        format!("{} child: Done", Selector::from(child.number))
    );
    let attachments = message.attachments();
    let [copy] = attachments.as_slice() else {
        panic!("{message:?}");
    };
    assert_eq!(std::fs::read_to_string(copy).unwrap(), "png");

    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&child.id),
            crate::removal::UnsavedWork::default(),
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let listed = manager.notifications.list(false, 50).await.unwrap();
    let kept = listed
        .iter()
        .find(|n| n.message == "Which layout?")
        .unwrap();
    assert_eq!(kept.files.len(), 1, "{kept:?}");
    assert!(kept.files[0].path().unwrap().exists());
    assert!(copy.exists());
}

#[tokio::test]
async fn a_message_to_the_user_sends_a_limited_number_of_files() {
    use crate::daemon::test_support::repository;
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "sender".into(), None, None, None)
        .await
        .unwrap();
    let shot = temp.path().join("shot.png");
    std::fs::write(&shot, "png").unwrap();
    let files = vec![NewFile::from(shot); shoal_protocol::files::MAX_SENT + 1];
    let sent = manager
        .coordination
        .send_alert(
            &*manager,
            &crate::daemon::test_support::caller_in(&SpaceSelector::id(&workspace.id)),
            crate::protocol::AlertTarget::Up,
            crate::daemon::alerts::Outgoing {
                message: "Look".into(),
                written_in: WrittenIn::HERE,
                attachments: files,
                wake: false,
            },
        )
        .await;
    assert!(sent.is_err());
    assert!(
        manager
            .spaces
            .attached_files(&SpaceSelector::id(&workspace.id))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        manager
            .notifications
            .list(false, 50)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_message_to_another_machine_s_space_waits_at_the_hub_while_that_machine_is_offline() {
    let (_temp, manager) = manager().await;
    away_on_offline_machine(&manager, None).await;
    let to = SpaceSelector::Number(90.into());
    let sent = manager.coordination.send_space_message(
        &*manager,
        Caller::root(),
        &to,
        "Rebase onto main".into(),
        Vec::new(),
    );
    let error = sent.await.unwrap_err();
    let queued = error.downcast_ref::<Queued>().expect("the hub holds it");
    assert_eq!(queued.name, "desk");
    let held = held_calls(&manager).await;
    let [call] = held.as_slice() else {
        panic!("the hub holds {held:?}");
    };
    assert!(
        call.contains("send_alert") && call.contains("Rebase onto main"),
        "{call}"
    );
}

#[tokio::test]
async fn a_message_to_another_machine_s_space_takes_no_files_of_this_one() {
    let (temp, manager) = manager().await;
    away_on_offline_machine(&manager, None).await;
    let file = temp.path().join("report.txt");
    std::fs::write(&file, "draft").unwrap();
    let to = SpaceSelector::Number(90.into());
    let attachments = vec![NewFile::from(file)];
    let sent = manager.coordination.send_space_message(
        &*manager,
        Caller::root(),
        &to,
        "See the report".into(),
        attachments,
    );
    let error = sent.await.unwrap_err().to_string();
    assert!(error.contains("machine desk"), "{error}");
    assert!(held_calls(&manager).await.is_empty());
}
