use super::*;
use crate::alerts::{ListedOn, MarkedOn, ShownAlert};
use crate::protocol::{AlertMethod, AlertTarget, ThreadMethod};
use crate::threads::{ThreadKind, ThreadOpening};
use shoal_ids::space_ids::SpaceId;

#[test]
fn a_withdrawal_targets_a_space_only_when_it_names_the_recipient() {
    let withdraw = |space: Option<SpaceSelector>, shown: Option<ShownAlert>| {
        Operation::Alert(AlertMethod::WithdrawAlert {
            id: 7,
            shown,
            space,
            from: None,
        })
    };
    assert_eq!(withdraw(None, None).target(), None);
    let space = SpaceSelector::Number(3.into());
    let named = withdraw(Some(space.clone()), None);
    assert_eq!(named.target(), Some(Target::Space(&space)));
    let shown = ShownAlert {
        seq: 4,
        machine: None,
        space: Some(SpaceId::from("w".to_owned())),
    };
    assert_eq!(withdraw(Some(space), Some(shown)).target(), None);
}

#[test]
fn a_read_mark_follows_a_space_but_stays_with_the_machine_that_listed_it() {
    let mark = |on: Option<MarkedOn>| {
        Operation::Alert(AlertMethod::MarkAlertsRead {
            alerts: Vec::new(),
            elsewhere: Default::default(),
            on,
        })
    };
    assert_eq!(mark(None).target(), None);
    let space = SpaceSelector::Number(3.into());
    let followed = mark(Some(MarkedOn::Space(space.clone())));
    assert_eq!(followed.target(), Some(Target::Space(&space)));
    assert_eq!(followed.forwarding(), Forwarding::Online);
    let listed = MarkedOn::Listed(ListedOn {
        space: SpaceId::from("w".to_owned()),
        machine: None,
    });
    assert_eq!(mark(Some(listed)).target(), None);
}

#[test]
fn a_thread_opened_as_a_space_targets_none_and_one_opened_with_a_space_acts_there() {
    let open = |from: Option<SpaceSelector>, to: Option<SpaceSelector>| {
        Operation::Thread(ThreadMethod::OpenThread {
            opening: ThreadOpening::named("Which base?"),
            kind: Some(ThreadKind::Question),
            to,
            from,
            written_in: WrittenIn::HERE,
        })
    };
    let to = SpaceSelector::Number(4.into());
    let from = SpaceSelector::Number(2.into());
    let with = open(None, Some(to.clone()));
    assert_eq!(with.target(), Some(Target::Acting(&to)));
    assert_eq!(open(Some(from), Some(to)).target(), None);
}

#[test]
fn a_users_text_reaches_another_machine_as_plain_text() {
    let mut sent = Operation::Alert(AlertMethod::SendAlert {
        to: AlertTarget::Up,
        from: None,
        written_in: WrittenIn::Here(Some("/work/three".into())),
        message: "See r12/pr42 (Fix login, open)".into(),
        attachments: Vec::new(),
        wake: false,
    });
    sent.leave_caller_machine();
    let Operation::Alert(AlertMethod::SendAlert { written_in, .. }) = sent else {
        panic!("{sent:?}");
    };
    assert_eq!(written_in, WrittenIn::PlainText);
}

#[test]
fn a_thread_named_by_its_own_number_alone_targets_none() {
    let show = |thread| Operation::Thread(ThreadMethod::ShowThread { thread });
    let full = ItemNumber {
        space: 5.into(),
        item: 2,
    };
    let shown = show(ThreadNumber::Full(full));
    assert_eq!(shown.target(), Some(Target::Item(&full)));
    assert_eq!(show(ThreadNumber::Own(2)).target(), None);
}

#[test]
fn a_forge_request_targets_the_space_of_its_context_and_none_of_a_checkout() {
    let space = SpaceSelector::Number(6.into());
    let labels = |context| {
        Operation::Item(crate::protocol::ItemMethod::Labels {
            target: RepoTarget {
                context: Some(context),
                repository: None,
            },
        })
    };
    let in_space = labels(ItemContext::space(space.clone()));
    assert_eq!(in_space.target(), Some(Target::Space(&space)));
    let checkout = labels(ItemContext::Checkout(
        shoal_ids::repository_ids::RepositoryId::generate(),
    ));
    assert_eq!(checkout.target(), None);
}

#[test]
fn a_request_with_files_attached_here_is_one_that_attaches_files() {
    let method = |attachments: serde_json::Value| serde_json::json!({"send_alert": {"to": {"space": {"space": "7"}}, "message": "hi", "attachments": attachments}});
    let attached = method(serde_json::json!([{"path": "/tmp/report.md"}]));
    assert!(attaches_files(&attached));
    assert!(!attaches_files(&method(serde_json::json!([]))));
    let rename = serde_json::json!({"set_space": {"space": "7", "change": {"name": "x"}}});
    assert!(!attaches_files(&rename));
    let issue = serde_json::json!({"open_issue": {"space": "7", "issue": {"title": "t",
        "attachments": [{"path": "/tmp/chart.png"}]}, "link": false}});
    assert!(attaches_files(&issue));
}

#[test]
fn an_unmerge_and_a_preparation_start_on_their_workspace_s_machine_without_the_caller_s_env() {
    use crate::protocol::operations::{OperationSpec, Preparation};
    let space = SpaceSelector::Number(8.into());
    let start = |spec| {
        Operation::Operations(OperationMethod::StartOperation {
            spec,
            env: Some([("HOME".to_owned(), "/caller".to_owned())].into()),
        })
    };
    let unmerge = OperationSpec::Unmerge {
        workspace: space.clone(),
    };
    let prepare = OperationSpec::Prepare {
        worktree: None,
        workspace: space.clone(),
        steps: Preparation::default(),
    };
    for spec in [unmerge, prepare] {
        let mut started = start(spec);
        assert_eq!(started.target(), Some(Target::Space(&space)));
        assert_eq!(started.forwarding(), Forwarding::Online);
        started.leave_caller_machine();
        let Operation::Operations(OperationMethod::StartOperation { env, .. }) = started else {
            unreachable!()
        };
        assert_eq!(env, None);
    }
    let open_pull = Operation::Operations(OperationMethod::StartPullOpening {
        workspace: space,
        options: Default::default(),
        env: None,
    });
    assert_eq!(open_pull.target(), None);
    assert_eq!(open_pull.forwarding(), Forwarding::Never);
}

#[test]
fn a_restore_checks_and_reopens_the_record_on_its_machine_only_while_online() {
    let space = SpaceSelector::id(&"gone".into());
    for method in [
        RemovalMethod::RemovedSpace {
            space: space.clone(),
            parent: None,
        },
        RemovalMethod::RestoreSpace {
            space: space.clone(),
            parent: None,
        },
    ] {
        let operation = Operation::Removal(method);
        assert_eq!(operation.target(), Some(Target::Record(&space)));
        assert_eq!(operation.kept(), Some(Keeps::Record));
        assert_eq!(operation.forwarding(), Forwarding::Online);
    }
}

#[test]
fn a_move_and_the_read_of_its_package_reach_the_machine_that_keeps_a_removed_record() {
    let id = shoal_ids::space_ids::SpaceId::from("gone".to_owned());
    let space = SpaceSelector::id(&id);
    let order = crate::transfer::MoveOrder {
        spaces: vec![id],
        destination: crate::transfer::MoveDestination::Held,
        recursive: true,
        keep: false,
        checkpoint: None,
        consent: None,
        check_only: false,
    };
    let moving = Operation::Operations(OperationMethod::StartMove {
        order: Box::new(order),
        env: None,
    });
    assert_eq!(moving.kept(), Some(Keeps::Record));
    let reading = Operation::Removal(RemovalMethod::ReadHeldPackage {
        space: space.clone(),
        of: crate::protocol::HeldPackageOf::Copy,
    });
    assert_eq!(reading.kept(), Some(Keeps::Record));
    let stopping = Operation::Removal(RemovalMethod::CheckStop { space });
    assert_eq!(stopping.kept(), None);
}

#[test]
fn an_added_worktree_goes_to_the_space_it_names_without_the_callers_directory() {
    let added = |space: Option<SpaceSelector>| {
        Operation::Workspace(crate::protocol::WorkspaceMethod::AddWorktree {
            space,
            repository: None,
            directory: Some("/home/user/app".into()),
            start: crate::protocol::WorktreeStart::Branch {
                branch: Some("fix".into()),
                base: None,
            },
            path: None,
            git_profile: None,
            issue: None,
            claim: Default::default(),
            options: Default::default(),
            env: Some(Default::default()),
        })
    };
    assert_eq!(added(None).target(), None);
    let space = SpaceSelector::Number(3.into());
    let mut named = added(Some(space.clone()));
    assert_eq!(named.target(), Some(Target::Space(&space)));

    named.leave_caller_machine();

    let Operation::Workspace(crate::protocol::WorkspaceMethod::AddWorktree {
        directory, env, ..
    }) = named
    else {
        unreachable!("the request stays an added worktree");
    };
    assert_eq!((directory, env), (None, None));
}
