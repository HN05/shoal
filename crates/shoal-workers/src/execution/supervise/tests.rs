use shoal_core::test_support::stalls::{HANG_LIMIT, guard, guard_within};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent_ends::{EndCause, EndingSignal, Load, SessionEnd, SignalTarget};
use shoal_protocol::model::Protection;
use std::{path::Path, time::Duration};

use super::*;
use crate::test_support::printed;
use crate::{
    execution::completion::{End, report_completion},
    model::Workspace,
    process::identity::Identity,
    protocol::{self, Reattach},
};
use tokio::{
    io::{AsyncWriteExt, BufReader},
    net::UnixStream,
};

#[tokio::test]
async fn adjacent_controls_survive_start_and_recovery_transitions() {
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let output = guard_within(
        2 * HANG_LIMIT,
        "the isolated execution control test",
        crate::test_support::isolated_test(
            root.path(),
            "execution::supervise::tests::adjacent_controls_child",
        )
        .output(),
    )
    .await
    .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
}

#[tokio::test]
#[ignore = "isolated wrapper launched by control regression"]
async fn adjacent_controls_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let root = std::env::current_dir().unwrap();
    let paths = Paths::for_test(&root);
    let plan = plan(&root);
    let (client, mut server) = UnixStream::pair().unwrap();
    let mut bytes = Vec::new();
    // A status report between them reaches the terminal, not the waits.
    let report = || Control::ProgramStatus {
        status: shoal_protocol::program_status::ProgramStatus {
            state: shoal_protocol::program_status::ProgramState::Idle,
            title: "workspace".into(),
            message: None,
            source: shoal_protocol::program_status::StatusSource::AgentHooksTurn,
        },
    };
    for control in [
        report(),
        Control::Started,
        report(),
        Control::OverloadStop {
            recover: true,
            protection: Protection {
                cause: EndCause::Pressure {
                    load: Load::Memory,
                    reading: None,
                },
                between_turns: false,
            },
        },
        Control::Stop {
            cause: Some(EndCause::Removal),
            removed: true,
            keep_place: false,
        },
    ] {
        protocol::write(&mut bytes, &control).await.unwrap();
    }
    // Deliver every control in one write, so they share a socket read.
    server.write_all(&bytes).await.unwrap();
    let (reader, writer) = client.into_split();
    let mut link = Link::new(BufReader::new(reader), writer);
    let daemon = async {
        let mut server = BufReader::new(server);
        assert!(matches!(
            protocol::read::<ExecutionEvent>(&mut server).await.unwrap(),
            ExecutionEvent::Started { .. }
        ));
        assert!(matches!(
            protocol::read::<ExecutionEvent>(&mut server).await.unwrap(),
            ExecutionEvent::Finished { exit_code: 143, .. }
        ));
        protocol::write(server.get_mut(), &Control::Finished { complete: true })
            .await
            .unwrap();
    };
    let wrapper = async {
        let (outcome, _) = supervise(
            &mut link,
            crate::caller::Caller::of(&paths),
            &plan,
            &[
                "/bin/sh".into(),
                "-c".into(),
                "while :; do sleep 1; done".into(),
            ],
            &Mode::Command,
            None,
            unsaved(),
        )
        .await
        .unwrap();
        assert!(matches!(
            outcome,
            Outcome::Paused {
                code: 143,
                stop: Halt::Protection { protection },
            } if protection.cause == EndCause::Pressure { load: Load::Memory, reading: None }
        ));
        assert!(matches!(
            super::super::pause::wait(&mut link, &mut super::super::pause::Place::lines())
                .await
                .unwrap(),
            super::super::pause::Waited::Cancelled { reason: Some(reason), removed: true, .. }
                if reason == "the workspace is being removed"
        ));
        assert!(
            report_completion(&mut link, End::exited(143), None, &Mode::Command)
                .await
                .unwrap()
        );
    };
    guard("the execution control exchange", async {
        tokio::join!(daemon, wrapper)
    })
    .await;
}

#[tokio::test]
async fn wrappers_reattach_report_late_exits_and_stop_when_refused() {
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let output = guard_within(
        2 * HANG_LIMIT,
        "the isolated reattachment test",
        crate::test_support::isolated_test(
            root.path(),
            "execution::supervise::tests::reattachment_child",
        )
        .output(),
    )
    .await
    .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
}

fn connected(paths: &Paths, plan: &ExecutionPlan) -> (Link, BufReader<UnixStream>) {
    let (client, server) = UnixStream::pair().unwrap();
    let (reader, writer) = client.into_split();
    let mut link = Link::new(BufReader::new(reader), writer);
    link.allow_reattach(
        paths,
        Reattach {
            narrowing: Default::default(),
            mode: None,
            model: Default::default(),
            execution: plan.id.clone(),
            wrapper: process::identity::capture(std::process::id())
                .unwrap()
                .unwrap(),
            child: None,
            group_id: 0,
            scope_token: plan.scope_token.clone(),
            agent: Some("codex".into()),
            recover: false,
            running_ms: 0,
            awaiting_restore: None,
            between_runs: false,
            reports_status: false,
            space_number: None,
        },
    );
    (link, BufReader::new(server))
}

async fn acknowledge_start(daemon: &mut BufReader<UnixStream>) -> (Option<Identity>, u32) {
    let ExecutionEvent::Started {
        child, group_id, ..
    } = protocol::read(daemon).await.unwrap()
    else {
        panic!("wrapper did not register its child");
    };
    protocol::write(daemon.get_mut(), &Control::Started)
        .await
        .unwrap();
    (child, group_id)
}

async fn accept_reattach(listener: &tokio::net::UnixListener) -> (Reattach, BufReader<UnixStream>) {
    let (stream, _) = listener.accept().await.unwrap();
    let mut stream = BufReader::new(stream);
    let request: protocol::Request = protocol::read(&mut stream).await.unwrap();
    let protocol::Method::Reattach(protocol::Reattachment::Reattach(reattach)) = request.method
    else {
        panic!("wrapper did not reattach");
    };
    assert!(request.scope.is_none());
    (reattach, stream)
}

async fn acknowledge_finish(daemon: &mut BufReader<UnixStream>, expected: i32) {
    let event = protocol::read::<ExecutionEvent>(daemon).await.unwrap();
    assert!(
        matches!(event, ExecutionEvent::Finished { exit_code, .. } if exit_code == expected),
        "{event:?}"
    );
    protocol::write(daemon.get_mut(), &Control::Finished { complete: true })
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "isolated wrapper launched by reattachment regression"]
async fn reattachment_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let root = std::env::current_dir().unwrap();
    let paths = Paths::for_test(&root);
    std::fs::create_dir_all(&paths.state).unwrap();
    let listener = tokio::net::UnixListener::bind(&paths.socket).unwrap();
    let plan = plan(&root);
    let mode = Mode::Command;
    let waiting = |marker: &str| -> Vec<OsString> {
        vec![
            "/bin/sh".into(),
            "-c".into(),
            format!("while [ ! -f {marker} ]; do sleep 0.05; done; touch {marker}-exited; exit 7")
                .into(),
        ]
    };

    // A planned restart: detach, reattach with the recorded identities, and
    // obey the new daemon's stop.
    let (mut link, mut daemon) = connected(&paths, &plan);
    let restarted = async {
        let (child, group_id) = acknowledge_start(&mut daemon).await;
        protocol::write(daemon.get_mut(), &Control::Detach)
            .await
            .unwrap();
        drop(daemon);
        let (reattach, mut daemon) = accept_reattach(&listener).await;
        assert_eq!(
            (reattach.execution, reattach.child),
            (plan.id.clone(), child)
        );
        assert_eq!(reattach.group_id, group_id);
        assert_eq!(reattach.scope_token, plan.scope_token);
        assert_eq!(
            reattach.agent.as_ref().map(|agent| agent.name()),
            Some("codex")
        );
        protocol::write(
            daemon.get_mut(),
            &protocol::Response::new(1, protocol::Body::Ok),
        )
        .await
        .unwrap();
        protocol::write(
            daemon.get_mut(),
            &Control::Stop {
                cause: Some(EndCause::Removal),
                removed: false,
                keep_place: false,
            },
        )
        .await
        .unwrap();
        acknowledge_finish(&mut daemon, 143).await;
    };
    let wrapper = async {
        let (outcome, _) = supervise(
            &mut link,
            crate::caller::Caller::of(&paths),
            &plan,
            &waiting("never"),
            &mode,
            None,
            unsaved(),
        )
        .await
        .unwrap();
        assert!(matches!(
            outcome,
            Outcome::Stopped {
                code: 143,
                cause: EndCause::Removal,
                ..
            }
        ));
        assert!(
            report_completion(&mut link, End::exited(143), None, &mode)
                .await
                .unwrap()
        );
    };
    tokio::join!(restarted, wrapper);

    // A crash during which the command exits: its status waits for the next daemon.
    let (mut link, mut daemon) = connected(&paths, &plan);
    let crashed = async {
        acknowledge_start(&mut daemon).await;
        drop(daemon);
        std::fs::write(root.join("release"), "").unwrap();
        while !root.join("release-exited").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let (_, mut daemon) = accept_reattach(&listener).await;
        protocol::write(
            daemon.get_mut(),
            &protocol::Response::new(1, protocol::Body::Ok),
        )
        .await
        .unwrap();
        acknowledge_finish(&mut daemon, 7).await;
    };
    let wrapper = async {
        let (outcome, _) = supervise(
            &mut link,
            crate::caller::Caller::of(&paths),
            &plan,
            &waiting("release"),
            &mode,
            None,
            unsaved(),
        )
        .await
        .unwrap();
        assert!(matches!(outcome, Outcome::Exited(7)));
        assert!(
            report_completion(&mut link, End::exited(7), None, &mode)
                .await
                .unwrap()
        );
    };
    tokio::join!(crashed, wrapper);

    // A daemon that no longer knows the execution stops the command, which
    // then saves its session as a stop does.
    let (mut link, mut daemon) = connected(&paths, &plan);
    let refused = async {
        acknowledge_start(&mut daemon).await;
        drop(daemon);
        let (_, mut daemon) = accept_reattach(&listener).await;
        let body = protocol::Body::error(
            protocol::ErrorCode::ExecutionFailed,
            "execution record is missing",
        );
        protocol::write(daemon.get_mut(), &protocol::Response::new(1, body))
            .await
            .unwrap();
    };
    let wrapper = async {
        let (outcome, _) = supervise(
            &mut link,
            crate::caller::Caller::of(&paths),
            &plan,
            &waiting("never"),
            &mode,
            None,
            unsaved(),
        )
        .await
        .unwrap();
        assert!(
            matches!(
                &outcome,
                Outcome::Paused {
                    code: 143,
                    stop: Halt::Pause { cause: EndCause::Refused { error }, removed: false, .. },
                } if error.contains("execution record is missing")
            ),
            "{outcome:?}"
        );
        let refusal = link.refusal().unwrap().to_string();
        assert!(refusal.contains("execution record is missing"), "{refusal}");
    };
    tokio::join!(refused, wrapper);
}

#[tokio::test]
async fn an_ended_session_saves_the_command_as_stopped() {
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let output = guard_within(
        2 * HANG_LIMIT,
        "the isolated ended session test",
        crate::test_support::isolated_test(
            root.path(),
            "execution::supervise::tests::ended_session_child",
        )
        .output(),
    )
    .await
    .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
}

#[tokio::test]
#[ignore = "isolated wrapper launched by ended session regression"]
async fn ended_session_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let root = std::env::current_dir().unwrap();
    let paths = Paths::for_test(&root);
    let plan = plan(&root);
    let mode = Mode::Command;
    let run =
        |script: &str| -> Vec<OsString> { vec!["/bin/sh".into(), "-c".into(), script.into()] };

    // The terminal closing hangs up the wrapper, which stops the command.
    let (mut link, mut daemon) = connected(&paths, &plan);
    let hangup = async {
        acknowledge_start(&mut daemon).await;
        rustix::process::kill_process(rustix::process::getpid(), Signal::HUP).unwrap();
    };
    let wrapper = async {
        supervise(
            &mut link,
            crate::caller::Caller::of(&paths),
            &plan,
            &run("while :; do sleep 1; done"),
            &mode,
            None,
            unsaved(),
        )
        .await
        .map(|(outcome, _)| outcome)
        .unwrap()
    };
    let ((), outcome) = tokio::join!(hangup, wrapper);
    assert!(
        matches!(
            outcome,
            Outcome::Paused {
                code: 129,
                stop: Halt::Ended {
                    end: SessionEnd {
                        signal: EndingSignal::Hangup,
                        reached: SignalTarget::Wrapper,
                    },
                    ..
                },
            }
        ),
        "{outcome:?}"
    );

    // A command the signal ends before the wrapper's own arrives ended the same way.
    let (mut link, mut daemon) = connected(&paths, &plan);
    let started = async {
        acknowledge_start(&mut daemon).await;
    };
    let wrapper = async {
        supervise(
            &mut link,
            crate::caller::Caller::of(&paths),
            &plan,
            &run("kill -TERM $$; sleep 60"),
            &mode,
            None,
            unsaved(),
        )
        .await
        .map(|(outcome, _)| outcome)
        .unwrap()
    };
    let ((), outcome) = tokio::join!(started, wrapper);
    assert!(
        matches!(
            outcome,
            Outcome::Paused {
                code: 143,
                stop: Halt::Ended {
                    end: SessionEnd {
                        signal: EndingSignal::Terminate,
                        reached: SignalTarget::Agent,
                    },
                    ..
                },
            }
        ),
        "{outcome:?}"
    );

    // A stop before a system shutdown pauses the command as a shutdown.
    let (mut link, mut daemon) = connected(&paths, &plan);
    let ready = root.join("ready");
    let shutdown = async {
        acknowledge_start(&mut daemon).await;
        // The command traps the stop only once it has said so.
        while !ready.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let control = Control::Pause {
            cause: EndCause::Shutdown,
            removed: false,
            shutdown: true,
            keep_place: false,
        };
        protocol::write(daemon.get_mut(), &control).await.unwrap();
    };
    let wrapper = async {
        supervise(
            &mut link,
            crate::caller::Caller::of(&paths),
            &plan,
            &run(&format!(
                "trap 'exit 3' TERM; touch {}; while :; do sleep 0.05; done",
                ready.display()
            )),
            &mode,
            None,
            unsaved(),
        )
        .await
        .map(|(outcome, _)| outcome)
        .unwrap()
    };
    let ((), outcome) = tokio::join!(shutdown, wrapper);
    assert!(
        matches!(
            &outcome,
            Outcome::Paused {
                code: 3,
                stop: Halt::Shutdown {
                    cause: EndCause::Shutdown
                },
            }
        ),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn a_signal_reaches_the_daemon_before_it_stops_a_command_whose_plan_reports_it() {
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let output = guard_within(
        2 * HANG_LIMIT,
        "the isolated signal report test",
        crate::test_support::isolated_test(
            root.path(),
            "execution::supervise::tests::signal_report_child",
        )
        .output(),
    )
    .await
    .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
}

#[tokio::test]
#[ignore = "isolated wrapper launched by signal report regression"]
async fn signal_report_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let root = std::env::current_dir().unwrap();
    let paths = Paths::for_test(&root);
    std::fs::create_dir_all(&paths.state).unwrap();
    let plan = ExecutionPlan {
        reports_signals: true,
        tier: shoal_protocol::executions::Tier::Work,
        ..plan(&root)
    };
    let mode = Mode::Command;
    let (ready, reported) = (root.join("ready"), root.join("reported"));
    // The command exits 3 when the daemon heard of the signal before it.
    let command: Vec<OsString> = vec![
        "/bin/sh".into(),
        "-c".into(),
        format!(
            "trap 'test -f {} && exit 3; exit 4' TERM; touch {}; while :; do sleep 0.05; done",
            reported.display(),
            ready.display()
        )
        .into(),
    ];
    let terminated = |outcome: &Outcome| match outcome {
        Outcome::Paused {
            code,
            stop: Halt::Ended { .. },
        } => Some(*code),
        _ => None,
    };

    // With no daemon to tell, the signal stops the command all the same.
    let (mut link, mut daemon) = connected(&paths, &plan);
    let signal = async {
        acknowledge_start(&mut daemon).await;
        terminate_once_ready(&ready).await;
    };
    let wrapper = async {
        supervise(
            &mut link,
            crate::caller::Caller::of(&paths),
            &plan,
            &command,
            &mode,
            None,
            unsaved(),
        )
        .await
        .map(|(outcome, _)| outcome)
    };
    let ((), outcome) = tokio::join!(signal, wrapper);
    assert_eq!(terminated(&outcome.unwrap()), Some(4));

    // A daemon hears of it under the execution's scope before the command stops.
    std::fs::remove_file(&ready).unwrap();
    let listener = tokio::net::UnixListener::bind(&paths.socket).unwrap();
    let (mut link, mut daemon) = connected(&paths, &plan);
    let signal = async {
        acknowledge_start(&mut daemon).await;
        terminate_once_ready(&ready).await;
        let (stream, _) = listener.accept().await.unwrap();
        let mut stream = BufReader::new(stream);
        let request: protocol::Request = protocol::read(&mut stream).await.unwrap();
        assert!(
            matches!(
                request.method,
                protocol::Method::Operation(protocol::Operation::Execution(
                    protocol::ExecutionMethod::SessionSignalled {
                        signal: protocol::SessionSignal::Terminate
                    }
                ))
            ),
            "{:?}",
            request.method
        );
        assert_eq!(request.scope.as_ref(), Some(&plan.scope_token));
        std::fs::write(&reported, "").unwrap();
        let response = protocol::Response {
            protocol: protocol::VERSION,
            id: request.id,
            more: false,
            body: protocol::Body::Ok,
        };
        protocol::write(stream.get_mut(), &response).await.unwrap();
    };
    let wrapper = async {
        supervise(
            &mut link,
            crate::caller::Caller::of(&paths),
            &plan,
            &command,
            &mode,
            None,
            unsaved(),
        )
        .await
        .map(|(outcome, _)| outcome)
    };
    let ((), outcome) = tokio::join!(signal, wrapper);
    assert_eq!(terminated(&outcome.unwrap()), Some(3));
}

/// The command says it traps the signal by creating `ready`.
async fn terminate_once_ready(ready: &Path) {
    while !ready.exists() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    rustix::process::kill_process(rustix::process::getpid(), Signal::TERM).unwrap();
}

#[tokio::test]
async fn a_command_has_the_terminal_before_its_registration() {
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let output = crate::test_support::in_new_terminal(
        root.path(),
        "execution::supervise::tests::terminal_child",
    )
    .await;
    assert!(output.status.success(), "{}", printed(&output));
}

#[tokio::test]
#[ignore = "isolated wrapper launched by terminal regression"]
async fn terminal_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let root = std::env::current_dir().unwrap();
    let paths = Paths::for_test(&root);
    let plan = plan(&root);
    let checked = root.join("checked");
    let (mut link, mut daemon) = connected(&paths, &plan);
    // The daemon acknowledges the command only after it checked whether it
    // has the terminal, so the check runs before any handoff that waits for
    // registration.
    let registration = async {
        let event = protocol::read::<ExecutionEvent>(&mut daemon).await.unwrap();
        assert!(matches!(event, ExecutionEvent::Started { .. }), "{event:?}");
        while !checked.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        protocol::write(daemon.get_mut(), &Control::Started)
            .await
            .unwrap();
    };
    let wrapper = async {
        supervise(
            &mut link,
            crate::caller::Caller::of(&paths),
            &plan,
            &[
                "perl".into(),
                "-MPOSIX".into(),
                "-e".into(),
                "my $foreground = POSIX::tcgetpgrp(0) == getpgrp(); \
                 open my $f, '>', shift; close $f; exit($foreground ? 0 : 3)"
                    .into(),
                checked.clone().into(),
            ],
            &Mode::Command,
            None,
            unsaved(),
        )
        .await
        .map(|(outcome, _)| outcome)
        .unwrap()
    };
    let ((), outcome) = tokio::join!(registration, wrapper);
    assert!(matches!(outcome, Outcome::Exited(0)), "{outcome:?}");
}

fn plan(root: &Path) -> ExecutionPlan {
    ExecutionPlan {
        id: ExecutionId::generate(),
        space: (&Workspace::new_record(
            "repo".into(),
            "worker".into(),
            root.to_owned(),
            crate::model::Head::Branch("worker".into()),
            crate::state::WorkspaceState::Ready,
        ))
            .into(),
        scope_token: "test-scope".into(),
        setup_cmd: None,
        copy_ignored: None,
        ports: vec![],
        environment: Default::default(),
        merge: None,
        reports_signals: false,
        tier: shoal_protocol::executions::Tier::Work,
    }
}

fn unsaved() -> Saving<'static> {
    Saving {
        restored_from: None,
    }
}

#[test]
fn a_command_a_signal_ended_was_interrupted_rather_than_ran_whole() {
    use std::os::unix::process::ExitStatusExt as _;
    let interrupted = Outcome::ended(ExitStatus::from_raw(Signal::INT.as_raw()), None);
    assert!(
        matches!(interrupted, Outcome::Interrupted(130)),
        "{interrupted:?}"
    );
    let failed = Outcome::ended(ExitStatus::from_raw(1 << 8), None);
    assert!(matches!(failed, Outcome::Exited(1)), "{failed:?}");
}

#[tokio::test]
async fn a_command_inside_an_admitted_one_stays_in_its_scope() {
    let admitted = crate::env::Environment::from_iter([(crate::env::ADMITTED_RUN, "1")]);
    assert!(launcher(Tier::Work, &admitted).await.is_empty());
}

fn linked() -> (Link, UnixStream) {
    let (client, server) = UnixStream::pair().unwrap();
    let (reader, writer) = client.into_split();
    (Link::new(BufReader::new(reader), writer), server)
}

#[tokio::test(start_paused = true)]
async fn a_start_the_daemon_keeps_alive_waits_past_the_gap_for_its_acknowledgement() {
    let (mut link, mut daemon) = linked();
    let keepalives =
        2 * timing::EXECUTION_START_TIMEOUT.as_secs() / timing::EXECUTION_KEEPALIVE.as_secs();
    let acknowledging = tokio::spawn(async move {
        for _ in 0..keepalives {
            tokio::time::sleep(timing::EXECUTION_KEEPALIVE).await;
            protocol::write(&mut daemon, &Control::Keepalive)
                .await
                .unwrap();
        }
        protocol::write(&mut daemon, &Control::Started)
            .await
            .unwrap();
        daemon
    });
    let waiting = tokio::time::Instant::now();
    let answer = start_answer(&mut link).await.unwrap();
    assert!(matches!(answer, Control::Started), "{answer:?}");
    assert!(waiting.elapsed() >= 2 * timing::EXECUTION_START_TIMEOUT);
    acknowledging.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_start_a_machine_stall_held_with_its_daemon_waits_for_the_acknowledgement() {
    let (mut link, mut daemon) = linked();
    let stall = Duration::from_secs(65);
    let acknowledging = tokio::spawn(async move {
        tokio::time::sleep(timing::EXECUTION_KEEPALIVE / 2).await;
        tokio::time::advance(stall).await;
        tokio::time::sleep(timing::EXECUTION_KEEPALIVE).await;
        protocol::write(&mut daemon, &Control::Started)
            .await
            .unwrap();
        daemon
    });
    let waiting = tokio::time::Instant::now();
    let answer = start_answer(&mut link).await.unwrap();
    assert!(matches!(answer, Control::Started), "{answer:?}");
    assert!(waiting.elapsed() > stall);
    acknowledging.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_start_the_daemon_goes_silent_on_fails_naming_what_it_waited_for() {
    let (mut link, _daemon) = linked();
    let waiting = tokio::time::Instant::now();
    let error = start_answer(&mut link).await.unwrap_err();
    assert_eq!(waiting.elapsed(), timing::EXECUTION_START_TIMEOUT);
    let message = format!("{error:#}");
    assert!(
        message.contains("did not acknowledge the command's start within 30s"),
        "{message}"
    );
}

#[test]
fn a_stop_that_keeps_the_place_keeps_it_whether_it_saves_or_not() {
    let stopped = Outcome::stopped_by(
        Ok(Control::Stop {
            cause: Some(EndCause::Conversion),
            removed: false,
            keep_place: true,
        }),
        143,
    );
    assert!(
        matches!(
            &stopped,
            Ok(Outcome::Stopped {
                keep_place: true,
                ..
            })
        ),
        "{stopped:?}"
    );
    let paused = Outcome::stopped_by(
        Ok(Control::Pause {
            cause: EndCause::Removal,
            removed: true,
            shutdown: false,
            keep_place: true,
        }),
        143,
    );
    let Ok(Outcome::Paused { stop, .. }) = &paused else {
        panic!("a pause keeps the agent's session: {paused:?}");
    };
    assert!(stop.keeps_place(), "{stop:?}");
}

#[tokio::test]
async fn a_stop_continues_a_paused_group_so_its_command_takes_the_signal() {
    use std::os::unix::process::ExitStatusExt as _;
    let mut child = tokio::process::Command::new("sleep")
        .arg("30")
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = Pid::from_raw(child.id().unwrap().cast_signed()).unwrap();
    let group = ProcessGroup(pid);
    group.send(Signal::STOP);

    let status = stop(&mut child, &group, Signal::TERM).await.unwrap();

    assert_eq!(status.signal(), Some(Signal::TERM.as_raw()), "{status:?}");
}
