use std::io;

use anyhow::{Context, anyhow};
use shoal_protocol::protocol::{ErrorCode, RemoteError};

use super::no_daemon_answered;

#[test]
fn a_create_waits_for_a_daemon_that_does_not_answer() {
    let refused = Err::<(), _>(io::Error::from(io::ErrorKind::ConnectionRefused));
    let refused = refused.context("connect to the daemon").unwrap_err();
    assert!(no_daemon_answered(&refused), "{refused:#}");
    let missing = anyhow::Error::from(io::Error::from(io::ErrorKind::NotFound));
    assert!(no_daemon_answered(&missing), "{missing:#}");
}

#[test]
fn a_daemon_s_refusal_or_a_failed_relay_refuses_the_create() {
    let refusal = anyhow::Error::from(RemoteError {
        code: ErrorCode::OperationFailed,
        message: "no CI job in s7 runs in containers".into(),
    });
    assert!(!no_daemon_answered(&refusal), "{refusal:#}");
    let relay = anyhow!("run the installed Shoal for the agent wrapper");
    assert!(!no_daemon_answered(&relay), "{relay:#}");
}
