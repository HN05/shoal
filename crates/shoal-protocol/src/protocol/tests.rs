use super::*;
use crate::alerts::Alert;
use crate::executions::ExecutionKind;
use crate::model::{ExecutionPlan, Workspace};
use serde::Deserialize;
use serde_json::json;
use shoal_ids::space_ids::SpaceId;

#[test]
fn method_names_are_their_protocol_tags() {
    assert_eq!(Method::from(DaemonMethod::Status).name(), "status");
    let watch = Method::from(AlertMethod::WatchAlerts {
        keep_unread: false,
        after: Default::default(),
    });
    assert_eq!(watch.name(), "watch_alerts");
}

#[test]
fn downloads_fit_frames_and_join_whole() {
    let download = crate::forge::download::Download {
        content_type: Some("image/png".into()),
        bytes: (0..MAX_FRAME * 3).map(|n| (n % 251) as u8).collect(),
    };
    let pieces = DownloadPiece::split(download.clone());
    let pages = frame_pages(pieces).unwrap();
    for page in &pages {
        assert!(serde_json::to_vec(page).unwrap().len() < MAX_FRAME - 512);
    }
    assert_eq!(
        DownloadPiece::join(pages.into_iter().flatten().collect()).unwrap(),
        download
    );
}

#[test]
fn daemon_error_codes_preserve_wire_spellings() {
    for (code, spelling) in [
        (ErrorCode::InvalidRequest, "invalid_request"),
        (ErrorCode::ProtocolMismatch, "protocol_mismatch"),
        (ErrorCode::Updating, "updating"),
        (ErrorCode::ScopeDenied, "scope_denied"),
        (ErrorCode::OperationFailed, "operation_failed"),
        (ErrorCode::ExecutionFailed, "execution_failed"),
        (ErrorCode::UnprovenStop, "unproven_stop"),
        (ErrorCode::Exiting, "exiting"),
        (ErrorCode::Starting, "starting"),
        (ErrorCode::NotFound, "not_found"),
        (ErrorCode::NameTaken, "name_taken"),
        (ErrorCode::NotReady, "not_ready"),
        (ErrorCode::UnsavedWork, "unsaved_work"),
        (ErrorCode::ApprovalDenied, "approval_denied"),
        (ErrorCode::SetupFailed, "setup_failed"),
        (ErrorCode::HookFailed, "hook_failed"),
        (ErrorCode::PushFailed, "push_failed"),
        (ErrorCode::Unknown("future_code".into()), "future_code"),
    ] {
        let wire = json!({"protocol": VERSION, "id": 7, "type": "error",
                "data": {"code": spelling, "message": "failed"}});
        let response = Response::new(7, Body::error(code.clone(), "failed"));
        assert_eq!(serde_json::to_value(response).unwrap(), wire);
        let response: Response = serde_json::from_value(wire).unwrap();
        let error = response.body.into_result().unwrap_err();
        let remote = error.downcast_ref::<RemoteError>().unwrap();
        assert_eq!(remote.code, code);
        assert_eq!(remote.message, "failed");
        let display = match code {
            ErrorCode::OperationFailed
            | ErrorCode::NotFound
            | ErrorCode::NameTaken
            | ErrorCode::NotReady
            | ErrorCode::UnsavedWork
            | ErrorCode::ApprovalDenied
            | ErrorCode::SetupFailed
            | ErrorCode::HookFailed
            | ErrorCode::PushFailed => "failed".to_owned(),
            ErrorCode::InvalidRequest
            | ErrorCode::ProtocolMismatch
            | ErrorCode::Updating
            | ErrorCode::ScopeDenied
            | ErrorCode::ExecutionFailed
            | ErrorCode::UnprovenStop
            | ErrorCode::StoppedAgent
            | ErrorCode::Exiting
            | ErrorCode::Starting
            | ErrorCode::NotImported
            | ErrorCode::MachineUnreachable
            | ErrorCode::StaleRevision
            | ErrorCode::Unconfirmed
            | ErrorCode::MoveInProgress
            | ErrorCode::IssueWorked
            | ErrorCode::DroppedOut
            | ErrorCode::Unknown(_) => format!("{spelling}: failed"),
        };
        assert_eq!(error.to_string(), display);
    }
    for code in [json!(null), json!(42), json!({"unknown": "future_code"})] {
        assert!(serde_json::from_value::<ErrorCode>(code).is_err());
    }
}

#[test]
fn workspace_hook_rejects_unknown_kinds() {
    assert!(
        serde_json::from_value::<Method>(serde_json::json!({
            "workspace_hook": {"workspace": "worker", "kind": "unknown"}
        }))
        .is_err()
    );
}

#[test]
fn pr_actions_preserve_existing_wire_fields() {
    use crate::links::pr::Action;
    for (action, url, clear) in [
        (
            Action::Watch {
                url: "https://forge.example/team/repo/pulls/7".parse().unwrap(),
                title: None,
            },
            Some("https://forge.example/team/repo/pulls/7"),
            false,
        ),
        (Action::Acknowledge, None, false),
        (Action::Clear, None, true),
    ] {
        let wire = json!({"set_pr": {"space": "worker", "url": url, "clear": clear}});
        let decoded: ItemMethod = serde_json::from_value(wire.clone()).unwrap();
        let ItemMethod::SetPr {
            space: workspace,
            action: decoded_action,
        } = &decoded
        else {
            panic!("wrong method")
        };
        assert_eq!(workspace, "worker");
        assert_eq!(decoded_action, &action);
        assert_eq!(serde_json::to_value(decoded).unwrap(), wire);
    }
    let decoded: ItemMethod =
        serde_json::from_value(json!({"set_pr": {"space": "worker", "clear": false}})).unwrap();
    assert!(matches!(
        decoded,
        ItemMethod::SetPr {
            action: Action::Acknowledge,
            ..
        }
    ));
}

#[test]
fn selective_unwatch_round_trips_and_rejects_conflicting_actions() {
    let wire = json!({"set_pr": {"space": "worker", "url": null, "clear": false, "unwatch": "https://forge.example/team/repo/pulls/7"}});
    let decoded: ItemMethod = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), wire);
    for action in [
        json!({"clear": true, "unwatch": "https://forge.example/team/repo/pulls/7"}),
        json!({"clear": false, "url": "https://forge.example/team/repo/pulls/8", "unwatch": "https://forge.example/team/repo/pulls/7"}),
    ] {
        assert!(serde_json::from_value::<crate::links::pr::Action>(action).is_err());
    }
}

#[test]
fn only_a_pr_watch_carries_a_title() {
    use crate::links::pr::Action;
    let url = "https://forge.example/team/repo/pulls/7";
    let wire = json!({"set_pr": {"space": "worker", "url": url, "clear": false, "title": "Fix"}});
    let decoded: ItemMethod = serde_json::from_value(wire.clone()).unwrap();
    let ItemMethod::SetPr {
        action: Action::Watch { title, .. },
        ..
    } = &decoded
    else {
        panic!("expected a PR watch")
    };
    assert_eq!(title.as_deref(), Some("Fix"));
    assert_eq!(serde_json::to_value(decoded).unwrap(), wire);
    let cleared = json!({"url": null, "clear": true, "title": "Fix"});
    assert!(serde_json::from_value::<Action>(cleared).is_err());
}

#[test]
fn pr_actions_reject_conflicting_wire_fields() {
    let error = serde_json::from_value::<ItemMethod>(
        json!({"set_pr": {"space": "worker", "url": "https://forge.example/team/repo/pulls/7", "clear": true}}),
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("clear cannot include a URL"),
        "{error}"
    );
    assert!(
        serde_json::from_value::<ItemMethod>(
            json!({"set_pr": {"space": "worker", "url": "https://forge.example/team/repo/pulls/7"}})
        )
        .is_err()
    );
}

#[test]
fn exit_requests_keep_their_wire_spelling() {
    for (exit, wire) in [(Exit::Stop, "stop"), (Exit::Restart, "restart")] {
        // Daemons of earlier releases read it without `when`, and exit at once.
        let Method::Exit(request) = serde_json::from_value(json!({"exit": wire})).unwrap() else {
            panic!("an exit request must keep its method name");
        };
        assert_eq!((request.exit, request.when), (exit, ExitWhen::Now));
        let waiting = ExitRequest {
            exit,
            when: ExitWhen::IfIdle,
        };
        let method = serde_json::to_value(Method::from(waiting)).unwrap();
        assert_eq!(method, json!({"exit": wire, "when": "if_idle"}));
    }
}

#[test]
fn reattachment_keeps_its_wire_spelling() {
    let wire = json!({"reattach": {
        "execution": "execution", "wrapper": {"pid": 2, "birth": "wrapper"},
        "child": null, "group_id": 2, "scope_token": "token"
    }});
    let Method::Reattach(Reattachment::Reattach(request)) = serde_json::from_value(wire).unwrap()
    else {
        panic!("reattachment must keep its method name");
    };
    assert!(request.agent.is_none() && !request.recover && !request.reports_status);
    assert_eq!(
        serde_json::to_value(Control::Detach).unwrap(),
        json!({"type": "detach"})
    );
}

#[test]
fn program_status_reports_keep_their_wire_spelling() {
    use crate::program_status::{ProgramState, ProgramStatus, Waits};
    let report = |state, message: Option<&str>| Control::ProgramStatus {
        status: ProgramStatus {
            state,
            title: "Fix login".into(),
            message: message.map(Into::into),
            turn: false,
        },
    };
    let blocked = report(
        ProgramState::Blocked {
            kind: Waits::Question,
        },
        Some("3.1: Which database?"),
    );
    assert_eq!(
        serde_json::to_value(&blocked).unwrap(),
        json!({"type": "program_status", "status": {
            "state": "blocked", "kind": "question",
            "title": "Fix login", "message": "3.1: Which database?"
        }})
    );
    let working = report(ProgramState::Working { progress: Some(40) }, None);
    let wire = serde_json::to_value(&working).unwrap();
    assert_eq!(
        wire,
        json!({"type": "program_status", "status": {
            "state": "working", "progress": 40, "title": "Fix login"
        }})
    );
    let Control::ProgramStatus { status } = serde_json::from_value(wire).unwrap() else {
        panic!("a program status report must read back as one");
    };
    assert_eq!(status.state, ProgramState::Working { progress: Some(40) });
}

#[test]
fn pause_reasons_are_optional_on_the_wire() {
    let control: Control = serde_json::from_value(json!({"type": "pause"})).unwrap();
    assert!(matches!(
        control,
        Control::Pause {
            reason: None,
            removed: false,
            shutdown: false,
            keep_place: false,
        }
    ));
    let control: Control = serde_json::from_value(json!({"type": "stop"})).unwrap();
    assert!(matches!(
        control,
        Control::Stop {
            reason: None,
            removed: false,
            keep_place: false,
        }
    ));
    let wire = serde_json::to_value(Control::Pause {
        reason: Some("shoal stop".into()),
        removed: false,
        shutdown: false,
        keep_place: false,
    })
    .unwrap();
    assert_eq!(wire, json!({"type": "pause", "reason": "shoal stop"}));
    // Wrappers from before the reason read it as their unit variant.
    #[derive(Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum Legacy {
        Pause,
    }
    assert!(matches!(
        serde_json::from_value::<Legacy>(wire).unwrap(),
        Legacy::Pause
    ));
}

#[test]
fn wrappers_from_before_shutdown_stops_read_them_as_pauses() {
    let wire = serde_json::to_value(Control::Pause {
        reason: Some("the system is shutting down".into()),
        removed: false,
        shutdown: true,
        keep_place: false,
    })
    .unwrap();
    assert_eq!(
        wire,
        json!({"type": "pause", "reason": "the system is shutting down", "shutdown": true})
    );
    #[derive(Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum Legacy {
        Pause { reason: Option<String> },
    }
    assert!(matches!(
        serde_json::from_value::<Legacy>(wire).unwrap(),
        Legacy::Pause { reason: Some(reason) } if reason == "the system is shutting down"
    ));
}

#[test]
fn wrappers_from_before_removed_stops_read_them_as_stops() {
    let wire = serde_json::to_value(Control::Stop {
        reason: Some("the workspace is being removed".into()),
        removed: true,
        keep_place: false,
    })
    .unwrap();
    assert_eq!(
        wire,
        json!({"type": "stop", "reason": "the workspace is being removed", "removed": true})
    );
    #[derive(Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum Legacy {
        Stop { reason: Option<String> },
    }
    assert!(matches!(
        serde_json::from_value::<Legacy>(wire).unwrap(),
        Legacy::Stop { reason: Some(reason) } if reason == "the workspace is being removed"
    ));
    let wire = serde_json::to_value(Control::Stop {
        reason: None,
        removed: false,
        keep_place: false,
    })
    .unwrap();
    assert_eq!(wire, json!({"type": "stop"}));
}

#[test]
fn wrappers_from_before_kept_places_read_them_as_stops() {
    let wire = serde_json::to_value(Control::Stop {
        reason: Some("its chat became a workspace".into()),
        removed: false,
        keep_place: true,
    })
    .unwrap();
    assert_eq!(
        wire,
        json!({"type": "stop", "reason": "its chat became a workspace", "keep_place": true})
    );
    #[derive(Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum Legacy {
        Stop { reason: Option<String> },
    }
    assert!(matches!(
        serde_json::from_value::<Legacy>(wire).unwrap(),
        Legacy::Stop { reason: Some(reason) } if reason == "its chat became a workspace"
    ));
}

#[test]
fn older_overload_controls_use_a_generic_reason() {
    let control: Control =
        serde_json::from_value(json!({"type": "overload_stop", "recover": false})).unwrap();
    assert!(matches!(
        control,
        Control::OverloadStop { recover: false, reason, resumes_when }
            if reason == "system overload" && resumes_when == "system load is healthy"
    ));
}

#[test]
fn tracked_execution_requests_require_a_known_kind() {
    let wrapper = crate::processes::Identity {
        pid: std::process::id(),
        birth: "test".into(),
        unique: None,
    };
    for (kind, spelling) in [
        (ExecutionKind::Command, "command"),
        (ExecutionKind::Setup, "setup"),
        (ExecutionKind::Merge, "merge"),
    ] {
        let method = ExecutionMethod::Execute {
            new_session: false,
            narrowing: Default::default(),
            mode: None,
            model: Default::default(),
            space: "worker".into(),
            wrapper: wrapper.clone(),
            kind,
            agent: Some("test-agent".into()),
            recover: false,
            source: None,
            job: false,
            publish: false,
            reattach: true,
            queue_entry: None,
            demo: None,
            origin: None,
            merge: None,
        };
        let encoded = serde_json::to_value(method).unwrap();
        assert_eq!(encoded["execute"]["kind"], spelling);
        let ExecutionMethod::Execute {
            kind: decoded,
            agent,
            ..
        } = serde_json::from_value(encoded).unwrap()
        else {
            panic!("execution must use the shared request");
        };
        assert_eq!(decoded, kind);
        assert_eq!(agent, Some("test-agent".into()));
    }
    for kind in [None, Some("unknown"), Some("Setup")] {
        let mut request = json!({"execute": {"space": "worker", "wrapper": wrapper}});
        if let Some(kind) = kind {
            request["execute"]["kind"] = kind.into();
        }
        assert!(serde_json::from_value::<Method>(request).is_err());
    }
    for method in ["prepare", "merge_workspace"] {
        assert!(
            serde_json::from_value::<Method>(json!({
                method: {"workspace": "worker", "wrapper": wrapper}
            }))
            .is_err()
        );
    }
}

#[test]
fn extraction_preserves_wire_shapes() {
    for (wire, expected) in [
        (json!({"type": "ok"}), "Ok"),
        (json!({"type": "spaces", "data": []}), "Spaces"),
        (
            json!({"type": "layered_config", "data": {"worktree_file": {}, "local_config": {}}}),
            "LayeredConfig",
        ),
        (json!({"type": "busy", "data": {"message": "busy"}}), "Busy"),
        (
            json!({"type": "error", "data": {"code": "future_code", "message": "failed"}}),
            "Error",
        ),
    ] {
        let body: Body = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(body.variant_name(), expected);
        assert_eq!(serde_json::to_value(&body).unwrap(), wire);
        match expected {
            "Ok" => <()>::try_from(body).unwrap(),
            "Spaces" => assert!(
                Vec::<crate::model::Space>::try_from(body)
                    .unwrap()
                    .is_empty()
            ),
            "LayeredConfig" => {
                RepositoryLayers::try_from(body).unwrap();
            }
            "Error" => {
                let error = DaemonStatus::try_from(body).unwrap_err();
                let remote = error.downcast_ref::<RemoteError>().unwrap();
                assert_eq!(remote.code, ErrorCode::Unknown("future_code".into()));
                assert_eq!(remote.message, "failed");
            }
            _ => assert_eq!(
                DaemonStatus::try_from(body).unwrap_err().to_string(),
                format!("unexpected daemon response; expected Status, received {expected}")
            ),
        }
    }
}

#[test]
fn stream_payloads_and_acknowledgements_preserve_remote_errors() {
    for error in [
        ExecutionPlan::try_from(Body::error(ErrorCode::ScopeDenied, "denied")).unwrap_err(),
        Alert::try_from(Body::error(ErrorCode::ScopeDenied, "denied")).unwrap_err(),
        <()>::try_from(Body::error(ErrorCode::ScopeDenied, "denied")).unwrap_err(),
    ] {
        let remote = error.downcast_ref::<RemoteError>().unwrap();
        assert_eq!(remote.code, ErrorCode::ScopeDenied);
        assert_eq!(remote.message, "denied");
    }
    let error = <()>::try_from(Body::Spaces(vec![])).unwrap_err();
    assert_eq!(
        error.to_string(),
        "unexpected daemon response; expected Ok, received Spaces"
    );
}

mod requests;

#[tokio::test]
async fn a_thread_too_large_for_a_frame_arrives_in_pieces_that_join() {
    let choices: Vec<String> = (1..=20).map(|number| format!("choice {number}")).collect();
    let post = |id: i64| {
        serde_json::json!({"id": id, "created_at": 0, "side": "holder", "sender": "space",
            "text": "Which?", "ui": crate::surfaces::Surface::choices(&choices, None, None)})
    };
    let thread: crate::threads::Thread = serde_json::from_value(serde_json::json!({
        "id": 1, "space_number": 2, "item": 3, "space_id": "w1", "space": "cache",
        "kind": "question", "name": "Which layout?", "opener": "space",
        "holder": {"kind": "user"}, "created_at": 0,
        "posts": (1..=40).map(post).collect::<Vec<_>>(),
    }))
    .unwrap();
    let response = Response::new(9, Body::SpaceThread(Box::new(thread.clone())));
    let frames = response.frames().unwrap();
    assert!(frames.len() > 2, "{}", frames.len());
    let mut wire = Vec::new();
    for frame in &frames {
        write(&mut wire, frame).await.unwrap();
    }
    let mut reader = tokio::io::BufReader::new(wire.as_slice());
    let joined = read_response(&mut reader).await.unwrap();
    let Body::SpaceThread(joined) = joined.body else {
        panic!("not a thread");
    };
    assert_eq!(*joined, thread);

    // A subscription's record of it arrives the same way.
    let record = crate::subscriptions::records::Record::Thread(Box::new(thread.clone()));
    let response = Response::new(10, Body::RecordChanged(record));
    let mut wire = Vec::new();
    for frame in response.frames().unwrap() {
        write(&mut wire, &frame).await.unwrap();
    }
    let mut responses = Responses::new(wire.as_slice());
    let Body::RecordChanged(crate::subscriptions::records::Record::Thread(joined)) =
        responses.next().await.unwrap().body
    else {
        panic!("not a thread's record");
    };
    assert_eq!(*joined, thread);
}

#[tokio::test]
async fn a_list_too_large_for_a_frame_arrives_in_pages_that_join() {
    let entries: Vec<String> = (0..4000).map(|n| format!("{n:>40}")).collect();
    let response = Response::new(7, Body::ApiResponse(entries.clone()));
    let frames = response.frames().unwrap();
    assert!(frames.len() > 1);
    let mut wire = Vec::new();
    for (index, frame) in frames.iter().enumerate() {
        assert_eq!(frame.more, index + 1 < frames.len());
        write(&mut wire, frame).await.unwrap();
    }
    let mut reader = tokio::io::BufReader::new(wire.as_slice());
    let joined = read_response(&mut reader).await.unwrap();
    assert!(!joined.more);
    assert_eq!(joined.id, 7);
    assert_eq!(Vec::<String>::try_from(joined.body).unwrap(), entries);

    // A response that fits is one frame, without the continuation flag.
    let small = Response::new(8, Body::ApiResponse(vec!["one".into()]));
    let frames = small.frames().unwrap();
    assert_eq!(frames.len(), 1);
    assert!(
        !serde_json::to_value(&frames[0])
            .unwrap()
            .as_object()
            .unwrap()
            .contains_key("more")
    );
}

/// A ready reply too large for a frame keeps its marks and skipped PRs.
#[tokio::test]
async fn ready_outcomes_too_large_for_a_frame_arrive_in_pages() {
    use crate::model::{ReadyMarks, ReadyOutcome, ReviewMark, SkippedPr};
    let ready = ReadyMarks {
        marks: (0..400)
            .map(|n| ReviewMark {
                kind: Some(crate::forge::items::link::ItemKind::Pr),
                url: Some(
                    format!("https://forge.invalid/team/project/pulls/{}", n + 1)
                        .parse()
                        .unwrap(),
                ),
                created_at: crate::time::UnixTime::from_seconds(1),
                warnings: Vec::new(),
            })
            .collect(),
        skipped: (0..400)
            .map(|n| SkippedPr {
                url: format!("https://forge.invalid/team/project/pulls/{}", 400 + n)
                    .parse()
                    .unwrap(),
                reason: "the PR is merged".into(),
            })
            .collect(),
    };
    let frames = Response::new(7, Body::ReadyOutcomes(ready.clone().into()))
        .frames()
        .unwrap();
    assert!(frames.len() > 1);
    let mut wire = Vec::new();
    for frame in &frames {
        write(&mut wire, frame).await.unwrap();
    }
    let mut reader = tokio::io::BufReader::new(wire.as_slice());
    let joined = read_response(&mut reader).await.unwrap();
    let joined = Vec::<ReadyOutcome>::try_from(joined.body).unwrap();
    assert_eq!(ReadyMarks::from(joined), ready);
}

/// The spaces a lookup finds arrive in pages when they outgrow a frame.
#[tokio::test]
async fn found_spaces_too_large_for_a_frame_arrive_in_pages() {
    use crate::{model::Space, state::WorkspaceState};
    let spaces: Vec<Space> = (0..1000)
        .map(|n| {
            Space::from(Workspace::new_record(
                "repo".into(),
                format!("workspace-{n}").as_str().into(),
                format!("/work/workspace-{n}").into(),
                crate::model::Head::Branch(format!("branch-{n}").into()),
                WorkspaceState::Ready,
            ))
        })
        .collect();
    let frames = Response::new(7, Body::Spaces(spaces.clone()))
        .frames()
        .unwrap();
    assert!(frames.len() > 1);
    let mut wire = Vec::new();
    for frame in &frames {
        write(&mut wire, frame).await.unwrap();
    }
    let mut reader = tokio::io::BufReader::new(wire.as_slice());
    let joined = read_response(&mut reader).await.unwrap();
    let joined = Vec::<Space>::try_from(joined.body).unwrap();
    let ids = |spaces: &[Space]| -> Vec<SpaceId> {
        spaces.iter().map(|space| space.id.clone()).collect()
    };
    assert_eq!(ids(&joined), ids(&spaces));
}

#[test]
fn an_answer_for_another_machine_names_the_machine_that_keeps_its_files() {
    let alert: Alert = serde_json::from_value(json!({
        "id": 1, "seq": 1, "created_at": 0, "kind": "message", "sender": "user", "message": "See",
        "read": false,
        "files": [{"id": 3, "space": "w", "name": "chart.png", "path": "/repo/.attachments/chart.png"}],
    }))
    .unwrap();
    let updates = crate::links::Updates {
        alerts: vec![alert.clone()],
        ..serde_json::from_value(json!({"updates": [], "timed_out": false})).unwrap()
    };
    let logged: crate::log::LogEntry = serde_json::from_value(json!({
        "type": "file", "id": 4, "created_at": 0, "kind": "file_added", "space_id": "w",
        "repository_id": null,
        "file": {
            "id": 3, "space": {"id": "w", "name": "charts", "kind": "workspace"},
            "source": "added", "name": "chart.png", "path": "/repo/.attachments/chart.png",
            "bytes": 3, "created_at": 0, "attached_by": {"kind": "user"},
        },
    }))
    .unwrap();
    let laptop = crate::hub::Machine {
        id: "laptop-id".to_owned().into(),
        name: "laptop".into(),
    };
    for mut body in [
        Body::Alert(alert.clone()),
        Body::Alerts(vec![alert]),
        Body::PrUpdates(updates),
        Body::LogEntries(vec![logged]),
    ] {
        body.kept_on(&laptop);
        let answered = serde_json::to_value(&body).unwrap().to_string();
        assert!(answered.contains(r#""machine":"laptop""#), "{answered}");
        assert!(!answered.contains("/repo/"), "{answered}");
    }
}

#[test]
fn an_answer_for_another_machine_names_that_machine_as_keeping_its_alerts() {
    let alert: Alert = serde_json::from_value(json!({
        "id": 1, "seq": 1, "created_at": 0, "kind": "message", "sender": "user", "message": "See",
        "read": false,
    }))
    .unwrap();
    let laptop = crate::hub::Machine {
        id: "laptop-id".to_owned().into(),
        name: "laptop".into(),
    };
    let desk = crate::hub::Machine {
        id: "desk-id".to_owned().into(),
        name: "desk".into(),
    };
    let copy = Alert {
        machine: Some(desk.clone()),
        ..alert.clone()
    };
    let mut body = Body::Alerts(vec![alert, copy]);
    body.kept_on(&laptop);
    let Body::Alerts(alerts) = body else {
        unreachable!()
    };
    let keepers: Vec<_> = (alerts.iter())
        .map(|alert| alert.machine.as_ref().map(|machine| machine.name.as_str()))
        .collect();
    // A copy of a third machine's alert stays that machine's.
    assert_eq!(keepers, [Some("laptop"), Some("desk")]);
}
