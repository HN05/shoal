use super::*;
use crate::test_daemon::daemon_speaking;
use shoal_core::test_support::stalls::guard;

#[tokio::test]
async fn a_report_the_upgraded_daemon_refuses_goes_through_the_installed_release() {
    let root = tempfile::tempdir().unwrap();
    let paths = crate::client::connection::CommandPaths::new(
        crate::paths::Paths::for_test(root.path()),
        None,
    );
    let binary = root.path().join("shoal");
    let received = root.path().join("received");
    // A new file each time, as an upgrade puts one there.
    let install = |script: &str| crate::test_support::install_test_script(&binary, script);
    install("#!/bin/sh\nexit 1\n");
    // The binary the wrapper started from, read before the upgrade.
    let origin = Origin::at(crate::installed::Executable::at(binary.clone()));
    let report = || crate::protocol::AgentMethod::ReportUpstreamReset {
        workspace: "w".into(),
        execution: "e".into(),
        resets_at: None,
    };
    let (daemon, _) = daemon_speaking(&paths, crate::protocol::VERSION + 1);
    // Before the upgrade replaced it, there is nothing to hand it to.
    send_from(&paths, &origin, report()).await.unwrap_err();
    assert!(!received.exists());
    install(&format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n",
        received.display()
    ));
    send_from(&paths, &origin, report()).await.unwrap();
    let args = std::fs::read_to_string(&received).unwrap();
    let args: Vec<_> = args.lines().collect();
    assert_eq!(
        args[args.len() - 3..args.len() - 1],
        ["internal", "proxy-report"]
    );
    let relayed: serde_json::Value = serde_json::from_str(args[args.len() - 1]).unwrap();
    assert_eq!(relayed["report_upstream_reset"]["execution"], "e");
    // Once refused, the wrapper goes to the installed release at once.
    std::fs::remove_file(&received).unwrap();
    daemon.abort();
    std::fs::remove_file(&paths.socket).unwrap();
    send_from(&paths, &origin, report()).await.unwrap();
    assert!(received.exists());
    // A wrapper the daemon never refused needs no relay.
    std::fs::remove_file(&received).unwrap();
    let origin = Origin::at(crate::installed::Executable::at(binary.clone()));
    let _daemon = daemon_speaking(&paths, crate::protocol::VERSION);
    send_from(&paths, &origin, report()).await.unwrap();
    assert!(!received.exists());
}

#[tokio::test]
async fn the_relay_refuses_requests_outside_the_wrappers_allowlist() {
    let root = tempfile::tempdir().unwrap();
    let paths = crate::client::connection::CommandPaths::new(
        crate::paths::Paths::for_test(root.path()),
        None,
    );
    for report in [
        r#"{"start_woken_turn":{"workspace":"w"}}"#,
        r#"{"report_wake_end":{"space":"w","ended":"stopped"}}"#,
    ] {
        assert!(send_relayed(&paths, report).await.is_err(), "{report}");
    }
    assert!(send_relayed(&paths, "not json").await.is_err());
    // After an upgrade, the keys an agent reads and the turns of an ACP agent
    // reach the daemon this way too.
    let (_daemon, methods) = daemon_speaking(&paths, crate::protocol::VERSION);
    for report in [
        r#"{"report_input":{"workspace":"w","execution":"e","at":1700000000}}"#,
        r#"{"set_agent_state":{"workspace":"w","state":"idle"}}"#,
        r#"{"report_turn_failure":{"workspace":"w","failure":"overloaded"}}"#,
    ] {
        assert_eq!(send_relayed(&paths, report).await.unwrap(), 0);
    }
    let sent = ["report_input", "set_agent_state", "report_turn_failure"];
    assert_eq!(*methods.lock().unwrap(), sent);
}

#[tokio::test]
async fn a_relayed_request_tells_a_refusal_from_an_unreachable_daemon() {
    let root = tempfile::tempdir().unwrap();
    let paths = CommandPaths::new(crate::paths::Paths::for_test(root.path()), None);
    let report = r#"{"set_agent_state":{"workspace":"w","state":"idle"}}"#;
    assert!(send_relayed(&paths, report).await.is_err());
    let (_daemon, _) = crate::test_daemon::daemon_refusing(&paths, crate::protocol::VERSION, &[0]);
    assert_eq!(send_relayed(&paths, report).await.unwrap(), REFUSED);

    let binary = root.path().join("shoal");
    for (status, refused) in [(REFUSED, true), (1, false)] {
        crate::test_support::install_test_script(&binary, "#!/bin/sh\nexit 1\n");
        let origin = Executable::at(binary.clone());
        crate::test_support::install_test_script(&binary, format!("#!/bin/sh\nexit {status}\n"));
        let error = relay(&paths, &origin, report).await.unwrap_err();
        assert_eq!(error.is::<RemoteError>(), refused, "{status}: {error:#}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_relayed_wait_outlasts_the_reattachment_but_not_a_lasting_refusal() {
    use crate::protocol::{Body, Response, timing};

    let root = tempfile::tempdir().unwrap();
    let paths = CommandPaths::new(crate::paths::Paths::for_test(root.path()), None);
    std::fs::create_dir_all(paths.socket.parent().unwrap()).unwrap();
    let listener = tokio::net::UnixListener::bind(&paths.socket).unwrap();
    let refuse = |mut times: usize| {
        let listener = &listener;
        async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let request: serde_json::Value = crate::protocol::read(&mut stream).await.unwrap();
                let body = if times > 0 {
                    times -= 1;
                    Body::error(ErrorCode::ScopeDenied, "expired or unknown workspace scope")
                } else {
                    Body::Ok
                };
                let response = Response::new(request["id"].as_u64().unwrap(), body);
                crate::protocol::write(&mut stream, &response)
                    .await
                    .unwrap();
            }
        }
    };
    let wait = r#"{"await_agent_wake":{"workspace":"w","due":true}}"#;
    for (refusals, code) in [(2, 0), (usize::MAX, REFUSED)] {
        let started = tokio::time::Instant::now();
        tokio::select! {
            ended = send_relayed(&paths, wait) => assert_eq!(ended.unwrap(), code),
            () = refuse(refusals) => unreachable!("the daemon serves until the wait ends"),
        }
        let lasted = started.elapsed() >= timing::DAEMON_RESTART_TIMEOUT;
        assert_eq!(lasted, code == REFUSED);
    }
}

/// The command line continues with the installed release on this error.
#[tokio::test]
async fn a_relayed_wait_that_a_further_upgrade_outdates_ends_on_the_mismatch() {
    let root = tempfile::tempdir().unwrap();
    let paths = CommandPaths::new(crate::paths::Paths::for_test(root.path()), None);
    let (_daemon, _) = daemon_speaking(&paths, crate::protocol::VERSION + 1);
    let wait = r#"{"await_agent_wake":{"workspace":"w","due":false}}"#;
    let error = send_relayed(&paths, wait).await.unwrap_err();
    assert!(
        error.is::<shoal_protocol::connection::ProtocolMismatch>(),
        "{error:#}"
    );
}

#[tokio::test]
async fn an_upgrade_preserves_the_wake_wait_phase_scope_and_hook() {
    let root = tempfile::tempdir().unwrap();
    let paths = CommandPaths::new(
        crate::paths::Paths::for_test(root.path()),
        Some("token".into()),
    );
    let binary = root.path().join("shoal");
    let received = root.path().join("received");
    crate::test_support::install_test_script(&binary, "#!/bin/sh\nexit 1\n");
    let origin = Origin::at(Executable::at(binary.clone()));
    let (_daemon, methods) = daemon_speaking(&paths, crate::protocol::VERSION + 1);
    crate::test_support::install_test_script(
        &binary,
        format!(
            "#!/bin/sh\ntest \"$SHOAL_SCOPE_TOKEN\" = token || exit 1\nfor arg do :; done\nprintf '%s' \"$arg\" > '{}'\n",
            received.display()
        ),
    );
    for (due, hooked) in [(true, None), (false, Some("e".into()))] {
        let wait = AgentMethod::AwaitAgentWake {
            workspace: "chat".into(),
            due,
            hooked,
        };
        let expected = serde_json::to_value(&wait).unwrap();
        send_from(&paths, &origin, wait).await.unwrap();
        let request = std::fs::read_to_string(&received).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&request).unwrap(),
            expected
        );
    }
    assert_eq!(*methods.lock().unwrap(), ["await_agent_wake"]);
}

#[tokio::test]
async fn a_relayed_wait_wakes_an_idle_chat_and_leaves_its_timer_for_the_prompt_hook() {
    use shoal_daemon::test_daemon::{TestDaemon, overload::chat_fixture};
    use shoal_protocol::{
        sleep::WakeTimer,
        space_names::SpaceSelector,
        state::{AgentState, ExecutionState, Sleep},
        time::UnixTime,
    };
    use shoal_store::test_support::seeds;

    let mut daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("child").await;
    let manager = daemon.manager.clone();
    let (chat, _) = chat_fixture(&manager, &workspace).await;
    let id = chat.id.clone();
    manager
        .store
        .write(move |tx| seeds::bare_execution(tx, "agent", &id, ExecutionState::Running))
        .await
        .unwrap();
    let paths = CommandPaths::new(manager.paths.clone(), None);
    let space = SpaceSelector::id(&chat.id);
    let at = UnixTime::now() + std::time::Duration::from_secs(3600);
    let timer = WakeTimer {
        at,
        message: Some("Check child launches".into()),
    };
    manager
        .agents
        .sleep(&*manager, &space, Some(Sleep::Turn), Some(timer))
        .await
        .unwrap();
    agents::set_state(&paths, space.clone(), AgentState::Idle, None, None, None)
        .await
        .unwrap();
    daemon.restart().await;
    manager
        .agents
        .fire_wake_timers(&*manager, at)
        .await
        .unwrap();

    let wait = serde_json::to_string(&AgentMethod::AwaitAgentWake {
        workspace: space.clone(),
        due: true,
        hooked: None,
    })
    .unwrap();
    guard("the relayed request", send_relayed(&paths, &wait))
        .await
        .unwrap();
    let updates = crate::client::agent_updates::updates(&paths, space)
        .await
        .unwrap();
    let [alert] = updates.alerts.as_slice() else {
        panic!("{updates:?}")
    };
    assert!(alert.message.contains("Check child launches"), "{alert:?}");
}
