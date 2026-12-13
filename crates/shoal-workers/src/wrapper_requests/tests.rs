use super::*;
use crate::test_daemon::daemon_speaking;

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
    send_from(&paths, &origin, report()).await;
    assert!(!received.exists());
    install(&format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n",
        received.display()
    ));
    send_from(&paths, &origin, report()).await;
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
    send_from(&paths, &origin, report()).await;
    assert!(received.exists());
    // A wrapper the daemon never refused needs no relay.
    std::fs::remove_file(&received).unwrap();
    let origin = Origin::at(crate::installed::Executable::at(binary.clone()));
    let _daemon = daemon_speaking(&paths, crate::protocol::VERSION);
    send_from(&paths, &origin, report()).await;
    assert!(!received.exists());
}

#[tokio::test]
async fn the_proxy_report_worker_sends_only_a_wrappers_reports() {
    let root = tempfile::tempdir().unwrap();
    let paths = crate::client::connection::CommandPaths::new(
        crate::paths::Paths::for_test(root.path()),
        None,
    );
    for report in [
        r#"{"set_agent_state":{"workspace":"w","state":"idle"}}"#,
        r#"{"report_turn_failure":{"workspace":"w","failure":"overloaded"}}"#,
    ] {
        assert!(send_relayed(&paths, report).await.is_err(), "{report}");
    }
    assert!(send_relayed(&paths, "not json").await.is_err());
    // After an upgrade, the keys an agent reads reach the daemon this way
    // too.
    let (_daemon, methods) = daemon_speaking(&paths, crate::protocol::VERSION);
    let input = r#"{"report_input":{"workspace":"w","execution":"e","at":1700000000}}"#;
    assert_eq!(send_relayed(&paths, input).await.unwrap(), 0);
    assert_eq!(*methods.lock().unwrap(), ["report_input"]);
}
