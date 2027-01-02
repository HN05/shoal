use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::transfer::Claim;
use std::os::unix::ffi::OsStringExt;

use clap::Parser;

use std::{ffi::OsString, path::Path};

use crate::{
    cli::{
        Cli, Command,
        args::{approvals::Decision, internal::*},
    },
    paths::Paths,
    sessions::HostName,
    workers::{Worker, internal_command},
};

fn parse(worker: Worker<'_>, json: bool) -> InternalCommand {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(root.path().join("home with spaces"));
    // An agent's environment keeps these for its whole run.
    let program = match worker {
        Worker::SecretTool { .. } | Worker::PushGate | Worker::GitCredential => {
            shoal_core::executable_link::path(&paths.state)
        }
        _ => std::env::current_exe().unwrap(),
    };
    let args = internal_command(&paths, json, worker).unwrap();
    assert_eq!(args[0], program);
    let cli = Cli::try_parse_from(args).unwrap();
    assert_eq!(cli.state_dir, Some(paths.state));
    assert_eq!((cli.json, cli.text), (json, !json));
    let Some(Command::Internal { command }) = cli.command else {
        panic!("expected an internal command");
    };
    command
}

#[test]
fn place_round_trips_host_close_when_done_and_focus() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(root.path());
    let cases = [
        (Some(HostName::Herdr), false, true),
        (Some(HostName::Herdr), true, false),
        (None, false, false),
    ];
    for (place, close_when_done, focused) in cases {
        let worker = Worker::Place {
            host: place,
            close_when_done,
            focused,
        };
        // The plan normally arrives in the place's environment.
        let mut args = internal_command(&paths, false, worker).unwrap();
        args.push("plan".into());
        let cli = Cli::try_parse_from(args).unwrap();
        assert_eq!(cli.state_dir.as_ref(), Some(&paths.state));
        let Some(Command::Internal {
            command:
                InternalCommand::Place(PlaceWorkerArgs {
                    host,
                    close_when_done: parsed,
                    focused: parsed_focus,
                    plan,
                }),
        }) = cli.command
        else {
            panic!("expected the place worker");
        };
        assert_eq!(host, place);
        assert_eq!(parsed, close_when_done);
        assert_eq!(parsed_focus, focused);
        assert_eq!(plan, "plan");
    }
}

#[test]
fn place_watch_round_trips_its_place_and_baseline() {
    for (json, instance, kept_at) in [
        (false, None, None),
        (true, Some("87854:1793121038"), Some("abc123")),
    ] {
        let InternalCommand::PlaceWatch(PlaceWatchArgs {
            host,
            workspace,
            place,
            instance: parsed_instance,
            kept_at: parsed_kept_at,
        }) = parse(
            Worker::PlaceWatch {
                host: HostName::Zmx,
                workspace: &SpaceId::from("workspace-id"),
                place: "fix-login",
                instance,
                kept_at,
            },
            json,
        )
        else {
            panic!("expected a place watcher");
        };
        assert_eq!(
            (host.as_str(), workspace.as_str(), place.as_str()),
            ("zmx", "workspace-id", "fix-login")
        );
        assert_eq!(parsed_instance.as_deref(), instance);
        assert_eq!(parsed_kept_at.as_deref(), kept_at);
    }
}

#[test]
fn the_herdr_watcher_of_earlier_releases_still_parses() {
    let cli =
        Cli::try_parse_from(["shoal", "internal", "herdr-watch", "workspace-id", "w1:t9"]).unwrap();
    let Some(Command::Internal {
        command: InternalCommand::HerdrWatch(HerdrWatchArgs { workspace, tab }),
    }) = cli.command
    else {
        panic!("expected the Herdr watcher");
    };
    assert_eq!(
        (workspace.as_str(), tab.as_str()),
        ("workspace-id", "w1:t9")
    );
}

#[test]
fn merge_round_trips_serialized_plan_and_globals() {
    let plan = r#"{"path":"/a path/with \"quotes\""}"#;
    let result = Path::new("/a path/result.json");
    for json in [false, true] {
        let InternalCommand::Merge(MergeWorkerArgs {
            plan: parsed_plan,
            result: parsed_result,
        }) = parse(Worker::Merge { plan, result }, json)
        else {
            panic!("expected merge worker");
        };
        assert_eq!(parsed_plan, plan);
        assert_eq!(parsed_result, result);
    }
}

#[test]
fn demo_round_trips_its_launch_and_literal_command() {
    let launch = r#"{"name":"web","host":"zmx","place":"a b"}"#;
    let command = vec!["sh".into(), "-c".into(), "echo $PORT; --json".into()];
    let InternalCommand::Demo(DemoWorkerArgs {
        workspace,
        launch: parsed_launch,
        command: parsed_command,
    }) = parse(
        Worker::Demo {
            workspace: &SpaceId::from("workspace-id"),
            launch,
            command: &command,
        },
        false,
    )
    else {
        panic!("expected demo worker");
    };
    assert_eq!(workspace, "workspace-id");
    assert_eq!(parsed_launch, launch);
    assert_eq!(parsed_command, command);
}

#[test]
fn runner_round_trips_its_key_configuration_directory_and_literal_command() {
    use shoal_protocol::runs::{CommandKey, Configured};

    let key = CommandKey::Named("test".into());
    let configured = Configured {
        definition: vec!["cargo".into(), "test".into(), "{diff_base}".into()],
        forwarded_arguments: true,
    };
    let (key_json, configured_json) = (
        serde_json::to_string(&key).unwrap(),
        serde_json::to_string(&configured).unwrap(),
    );
    let command: Vec<OsString> = vec!["--json".into(), "a b".into(), "--".into()];
    let arrival = Some(shoal_protocol::time::UnixTime::from_seconds(1_700_000_000));
    for (configured_json, now, directory, arrived_at) in [
        (
            Some(configured_json.as_str()),
            true,
            Some(Path::new("crates/api")),
            arrival,
        ),
        (None, false, None, None),
    ] {
        let InternalCommand::Runner(args) = parse(
            Worker::Runner {
                run: &"run-id".into(),
                workspace: &SpaceId::from("workspace-id"),
                result: Path::new("/tmp/runs/run-id.end"),
                key: &key_json,
                configured: configured_json,
                now,
                directory,
                arrived_at,
                command: &command,
            },
            false,
        ) else {
            panic!("expected the runner");
        };
        assert_eq!(args.run.as_str(), "run-id");
        assert_eq!(args.workspace, "workspace-id");
        assert_eq!(args.result, Path::new("/tmp/runs/run-id.end"));
        assert_eq!(args.key, key);
        let parsed = configured_json.map(|_| configured.clone());
        assert_eq!(args.configured, parsed);
        assert_eq!(args.now, now);
        assert_eq!(args.directory.as_deref(), directory);
        assert_eq!(args.arrived_at, arrived_at);
        assert_eq!(args.command, command);
    }
}

#[test]
fn follow_run_round_trips_its_run_and_output_files() {
    let output = shoal_protocol::handed_runs::RunOutput {
        stdout: "/tmp/space with spaces/shoal-runs/run-id.out".into(),
        stderr: "/tmp/space with spaces/shoal-runs/run-id.err".into(),
    };
    let InternalCommand::FollowRun(args) = parse(
        Worker::FollowRun {
            run: &"run-id".into(),
            output: &output,
        },
        true,
    ) else {
        panic!("expected the follower");
    };
    assert_eq!(args.run.as_str(), "run-id");
    assert_eq!((args.stdout, args.stderr), (output.stdout, output.stderr));
}

#[test]
fn placing_a_demo_round_trips_its_demo_and_literal_command() {
    let demo = r#"{"id":"launch","name":"web"}"#;
    let command = vec!["sh".into(), "-c".into(), "echo $PORT; --json".into()];
    let InternalCommand::PlaceDemo(PlaceDemoArgs {
        workspace,
        demo: parsed_demo,
        command: parsed_command,
    }) = parse(
        Worker::PlaceDemo {
            workspace: &SpaceId::from("workspace-id"),
            demo,
            command: &command,
        },
        false,
    )
    else {
        panic!("expected the demo placing worker");
    };
    assert_eq!(workspace, "workspace-id");
    assert_eq!(parsed_demo, demo);
    assert_eq!(parsed_command, command);
}

#[test]
fn menu_workers_round_trip_their_view() {
    let InternalCommand::MenuRows(MenuRowsArgs { view }) =
        parse(Worker::MenuRows { view: "inbox" }, false)
    else {
        panic!("expected menu rows worker");
    };
    assert_eq!(view, crate::cli::commands::menu::View::Inbox);
    assert!(matches!(
        parse(Worker::MenuNext, false),
        InternalCommand::MenuNext(MenuNextArgs {})
    ));
}

#[test]
fn the_space_overview_worker_takes_the_id_its_picker_appends() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(root.path());
    let mut args = internal_command(&paths, false, Worker::SpaceOverview).unwrap();
    args.push("8399cf16-eaf4-4b70-8fa5-d29d48557f96".into());
    let Some(Command::Internal {
        command: InternalCommand::SpaceOverview(SpaceOverviewArgs { space }),
    }) = Cli::try_parse_from(args).unwrap().command
    else {
        panic!("expected space overview worker");
    };
    assert_eq!(space, "8399cf16-eaf4-4b70-8fa5-d29d48557f96");
}

#[test]
fn the_entity_details_worker_takes_the_selector_its_picker_appends() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(root.path());
    for space in [None, Some(SpaceSelector::from("3"))] {
        let worker = Worker::EntityDetails {
            space: space.as_ref(),
        };
        let mut args = internal_command(&paths, false, worker).unwrap();
        args.push("r2/pr7".into());
        let Some(Command::Internal {
            command: InternalCommand::EntityDetails(parsed),
        }) = Cli::try_parse_from(args).unwrap().command
        else {
            panic!("expected entity details worker");
        };
        assert_eq!(parsed.entity.to_string(), "r2/pr7");
        assert_eq!(parsed.space, space);
    }
}

#[test]
fn approval_workers_round_trip_their_space_and_decision() {
    for space in [None, Some(SpaceSelector::from("3"))] {
        let InternalCommand::ApprovalRows(ApprovalRowsArgs { space: parsed }) = parse(
            Worker::ApprovalRows {
                space: space.as_ref(),
            },
            false,
        ) else {
            panic!("expected approval rows worker");
        };
        assert_eq!(parsed, space);
    }
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(root.path());
    for decision in [Decision::Approve, Decision::Deny] {
        // The picker appends the highlighted row.
        let mut args = internal_command(
            &paths,
            false,
            Worker::ApprovalDecide {
                decision: decision.into(),
            },
        )
        .unwrap();
        args.push("3:12".into());
        let Some(Command::Internal {
            command:
                InternalCommand::ApprovalDecide(ApprovalDecideArgs {
                    decision: parsed,
                    row,
                }),
        }) = Cli::try_parse_from(args).unwrap().command
        else {
            panic!("expected approval decide worker");
        };
        assert_eq!((parsed, row.as_str()), (decision, "3:12"));
    }
}

#[test]
fn copy_ignored_round_trips_excludes_and_optional_setup_command() {
    let exclude = ["-dash/".to_owned(), "!negated".into(), "target/".into()];
    for setup_cmd in [None, Some(Path::new("/repo/--setup 'literal'.sh"))] {
        for exclude in [&exclude[..], &[]] {
            let InternalCommand::CopyIgnored(CopyIgnoredArgs {
                exclude: parsed_exclude,
                setup_cmd: parsed_setup_cmd,
            }) = parse(Worker::CopyIgnored { exclude, setup_cmd }, false)
            else {
                panic!("expected copy-ignored worker");
            };
            assert_eq!(parsed_exclude, exclude);
            assert_eq!(parsed_setup_cmd.as_deref(), setup_cmd);
        }
    }
}

#[test]
fn detached_round_trips_literal_arguments_and_globals() {
    let log = Path::new("/logs/session log");
    let command = vec![
        "tool".into(),
        "--json".into(),
        "--state-dir".into(),
        "literal ; $value".into(),
        OsString::from_vec(vec![0xff]),
    ];
    let happy = shoal_protocol::executions::TrackedAgent {
        narrowing: Default::default(),
        mode: "plan".into(),
        name: "happy-codex".into(),
        model: crate::agent::ModelChoice {
            model: Some("gpt; $model".into()),
            effort: Some("high".into()),
        },
        new_session: Some(shoal_protocol::executions::NewSession::Unprompted),
    };
    // An app's restore takes what the stopped execution saved as it starts.
    let restores = vec![shoal_ids::execution_ids::ExecutionId::from("stopped")];
    for json in [false, true] {
        // A CI job's runner runs no agent; an ACP agent's wrapper starts its
        // session from a file.
        let opening = Path::new("/state/agent opening.json");
        let fifo = Path::new("/tmp/job dir/jobserver");
        let engine = shoal_core::workers::EngineProxy {
            socket: Path::new("/state/runner/job/engine.sock"),
            upstream: Path::new("/run/user/1000/docker.sock"),
        };
        for (agent, (job, jobserver, engine), acp) in [
            (None, (true, Some(fifo), Some(engine)), None),
            (None, (true, None, None), None),
            (Some(&happy), (false, None, None), None),
            (Some(&happy), (false, None, None), Some(opening)),
        ] {
            let InternalCommand::Detached(DetachedArgs {
                workspace,
                log: parsed_log,
                agent: parsed_agent,
                model,
                mode,
                narrowing,
                new_session,
                job: parsed_job,
                jobserver: parsed_jobserver,
                engine_socket,
                engine_upstream,
                restores: parsed_restores,
                acp: parsed_acp,
                command: parsed_command,
            }) = parse(
                Worker::Detached {
                    workspace: &SpaceId::from("workspace-id"),
                    log,
                    agent,
                    job,
                    jobserver,
                    engine,
                    restores: &restores,
                    acp,
                    command: &command,
                },
                json,
            )
            else {
                panic!("expected detached worker");
            };
            assert_eq!(workspace, "workspace-id");
            assert_eq!(parsed_log, log);
            assert_eq!(parsed_job, job);
            assert_eq!(parsed_jobserver.as_deref(), jobserver);
            assert_eq!(engine_socket.as_deref(), engine.map(|engine| engine.socket));
            assert_eq!(
                engine_upstream.as_deref(),
                engine.map(|engine| engine.upstream)
            );
            assert_eq!(parsed_restores, restores);
            assert_eq!(parsed_acp.as_deref(), acp);
            assert_eq!(
                parsed_agent.as_ref().map(|agent| agent.name()),
                agent.map(|agent| agent.name.name())
            );
            let model = crate::agent::ModelChoice::from(model);
            assert_eq!(
                model,
                agent.map(|agent| agent.model.clone()).unwrap_or_default()
            );
            let expected = agent.map_or(crate::config::modes::ModeName::DEFAULT, |agent| {
                agent.mode.clone()
            });
            assert_eq!(mode, expected);
            assert!(narrowing.is_empty());
            assert_eq!(new_session, agent.and_then(|agent| agent.new_session));
            assert_eq!(parsed_command, command);
        }
    }
}

#[test]
fn secret_tool_round_trips_launchers_and_tool() {
    let launchers = Path::new("/state/secret tools");
    let InternalCommand::SecretTool(SecretToolArgs {
        launchers: parsed_launchers,
        tool,
        args,
    }) = parse(
        Worker::SecretTool {
            launchers,
            tool: "agent-browser",
        },
        false,
    )
    else {
        panic!("expected secret tool worker");
    };
    assert_eq!(parsed_launchers, launchers);
    assert_eq!(tool, "agent-browser");
    assert!(args.is_empty());
}

#[test]
fn session_round_trips_restores_and_literal_arguments() {
    let command = vec![
        "claude".into(),
        "--".into(),
        "literal ; $value".into(),
        OsString::from_vec(vec![0xff]),
    ];
    let effort = crate::agent::ModelChoice {
        model: None,
        effort: Some("low".into()),
    };
    for (restores, close_in, model, new) in [
        (vec![], None, Default::default(), true),
        (
            vec![ExecutionId::from("stopped"), "command".into()],
            Some(HostName::Zmx),
            effort,
            false,
        ),
    ] {
        let InternalCommand::Session(SessionArgs {
            space,
            agent,
            model: parsed_model,
            mode,
            narrowing,
            new_session,
            restores: parsed_restores,
            command: parsed_command,
            host,
            close_in: parsed_close_in,
            manual,
        }) = parse(
            Worker::Session {
                space: &SpaceId::from("space-id"),
                agent: &shoal_protocol::executions::TrackedAgent {
                    narrowing: Default::default(),
                    mode: "chat".into(),
                    name: "claude".into(),
                    model: model.clone(),
                    new_session: new.then_some(shoal_protocol::executions::NewSession::Prompted),
                },
                restores: &restores,
                command: &command,
                host: HostName::Rex,
                close_in,
                manual: new,
            },
            false,
        )
        else {
            panic!("expected session worker");
        };
        assert_eq!(space, "space-id");
        assert_eq!(agent, "claude");
        assert_eq!(mode, "chat");
        assert!(narrowing.is_empty());
        let opened = new.then_some(shoal_protocol::executions::NewSession::Prompted);
        assert_eq!(new_session, opened);
        assert_eq!(crate::agent::ModelChoice::from(parsed_model), model);
        assert_eq!(parsed_restores, restores);
        assert_eq!(parsed_command, command);
        assert_eq!(host, HostName::Rex);
        assert_eq!(parsed_close_in, close_in);
        assert_eq!(manual, new);
    }
}

#[test]
fn queue_start_round_trips_its_entry() {
    let InternalCommand::QueueStart(QueueStartArgs { entry }) =
        parse(Worker::QueueStart { entry: "entry-id" }, false)
    else {
        panic!("expected queue start worker");
    };
    assert_eq!(entry, "entry-id");
}

#[test]
fn operation_parses_without_arguments() {
    assert!(matches!(
        parse(Worker::Operation, false),
        InternalCommand::Operation(OperationArgs {})
    ));
}

#[test]
fn gateway_parses_without_arguments() {
    assert!(matches!(
        parse(Worker::Gateway, false),
        InternalCommand::Gateway(GatewayArgs {})
    ));
}

#[test]
fn import_moved_round_trips_its_claim_and_resume() {
    let ticket = shoal_ids::move_tickets::MoveTicket::generate();
    let claims = [
        (Claim::Move(ticket), true),
        (Claim::Takeover, true),
        (Claim::Plain, false),
    ];
    for (claim, resume) in claims {
        let InternalCommand::ImportMoved(ImportMovedArgs {
            ticket,
            takeover,
            no_resume,
        }) = parse(
            Worker::ImportMoved {
                claim: &claim,
                resume,
            },
            true,
        )
        else {
            panic!("expected import-moved worker");
        };
        let parsed = match (ticket, takeover) {
            (Some(ticket), false) => Claim::Move(ticket),
            (None, true) => Claim::Takeover,
            (None, false) => Claim::Plain,
            (Some(_), true) => panic!("a ticket and a takeover together"),
        };
        assert_eq!((parsed, no_resume), (claim, !resume));
    }
}

#[test]
fn place_sessions_distinguishes_a_restore_from_a_fork() {
    let repository = shoal_ids::repository_ids::RepositoryId::generate();
    for repository in [Some(&repository), None] {
        let parsed = parse(Worker::PlaceSessions { repository }, true);
        let InternalCommand::PlaceSessions(args) = parsed else {
            panic!("expected place-sessions worker");
        };
        assert_eq!(args.repository.as_ref(), repository);
        assert!(!args.restored);
    }
    let InternalCommand::PlaceSessions(args) = parse(Worker::PlaceRestoredSessions, true) else {
        panic!("expected place-sessions worker");
    };
    assert!(args.restored);
}

#[test]
fn proxy_report_round_trips_its_json() {
    let report = r#"{"report_upstream_reset":{"workspace":"w","execution":"e"}}"#;
    let InternalCommand::ProxyReport(ProxyReportArgs { report: parsed }) =
        parse(Worker::ProxyReport { report }, true)
    else {
        panic!("expected proxy report worker");
    };
    assert_eq!(parsed, report);
}

#[test]
fn take_over_round_trips_the_agent_and_its_connection() {
    let log = Path::new("/logs/session log");
    let agent = shoal_protocol::executions::TrackedAgent {
        narrowing: crate::config::permissions::PermissionsConfig::assigned(
            &["push=propose".into()],
        )
        .unwrap(),
        mode: "plan".into(),
        name: "happy codex".into(),
        model: crate::agent::ModelChoice {
            model: Some("m1".into()),
            effort: Some("high".into()),
        },
        new_session: None,
    };
    let launched: Vec<std::ffi::OsString> =
        ["claude", "--append-system-prompt", "rules", "Issue #1"]
            .map(Into::into)
            .into();
    let saved = crate::execution::recovery::LastSession {
        execution: "execution-id".into(),
        agent: "happy codex".into(),
        session: Some("session-id".into()),
        moved: false,
        copied: None,
        converted: false,
        handoff: None,
        restart: None,
        origin: None,
        stop: Some(crate::execution::recovery::Stop {
            cause: Some(shoal_protocol::agent_ends::EndCause::Pressure {
                load: shoal_protocol::agent_ends::Load::Memory,
                reading: None,
            }),
            at: None,
        }),
        turn: None,
        model: agent.model.clone(),
        mode: agent.mode.clone(),
        narrowing: agent.narrowing,
    };
    for (saved, log, first_launch) in [
        (None, None, None),
        (Some(&saved), Some(log), Some(launched.as_slice())),
    ] {
        let InternalCommand::TakeOver(TakeOverArgs {
            workspace,
            agent: parsed_agent,
            model,
            mode,
            narrowing,
            connection,
            saved: parsed_saved,
            log: parsed_log,
            first_launch: parsed_first_launch,
        }) = parse(
            Worker::TakeOver {
                workspace: &SpaceId::from("workspace-id"),
                agent: &agent,
                connection: 7,
                saved,
                log,
                first_launch,
            },
            false,
        )
        else {
            panic!("expected take-over worker");
        };
        assert_eq!(workspace, "workspace-id");
        assert_eq!(parsed_agent, "happy codex");
        assert_eq!(crate::agent::ModelChoice::from(model), agent.model);
        assert_eq!(mode, "plan");
        assert_eq!(narrowing, agent.narrowing);
        assert_eq!(connection, 7);
        assert_eq!(parsed_saved.as_deref(), saved);
        assert_eq!(parsed_log.as_deref(), log);
        assert_eq!(parsed_first_launch, first_launch.unwrap_or_default());
    }
}
