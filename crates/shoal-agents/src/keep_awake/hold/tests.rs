use std::sync::Arc;

use shoal_core::config::Config;
use shoal_daemon_base::alerts::AlertKind;

use super::*;
use crate::stand_in::Fixture;

#[tokio::test]
async fn a_failed_inhibitor_is_retried_under_another_config() {
    let fixture = Fixture::new().await;
    // `cat` holds, reading the input the daemon keeps open.
    let holds: &[&str] = &["sh", "-c", "$0"];
    let config = fixture.agents.config.current();
    let hold = Hold::Failed(config.clone());
    let hold = update(&*fixture.daemon, hold, (true, false), &config, holds).await;
    assert!(matches!(hold, Hold::Failed(_)));
    let reloaded = Arc::new(Config::default());
    let hold = update(&*fixture.daemon, hold, (true, false), &reloaded, holds).await;
    assert!(matches!(hold, Hold::Held(_)));
    let hold = update(&*fixture.daemon, hold, (false, false), &reloaded, holds).await;
    assert!(matches!(hold, Hold::Released));
    // A failure to start notifies and waits for the next config.
    let missing: &[&str] = &["/nonexistent/shoal-inhibitor"];
    let hold = update(&*fixture.daemon, hold, (true, false), &reloaded, missing).await;
    assert!(matches!(hold, Hold::Failed(ref failed) if Arc::ptr_eq(failed, &reloaded)));
    let notified = fixture.recorded.notified.lock().unwrap();
    assert_eq!(notified[0].0, AlertKind::KeepAwakeFailed);
}

#[tokio::test]
async fn a_released_inhibitor_has_exited() {
    let fixture = Fixture::new().await;
    // `cat` holds, reading the input the daemon keeps open.
    let holds: &[&str] = &["sh", "-c", "$0"];
    let config = fixture.agents.config.current();
    let hold = update(
        &*fixture.daemon,
        Hold::Released,
        (true, false),
        &config,
        holds,
    )
    .await;
    let Hold::Held(inhibitor) = &hold else {
        panic!("the inhibitor did not start");
    };
    let pid = inhibitor.child.id().unwrap().to_string();
    let hold = update(&*fixture.daemon, hold, (false, false), &config, holds).await;
    assert!(matches!(hold, Hold::Released));
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(!alive.success(), "the inhibitor {pid} still runs");
}

#[tokio::test]
async fn a_sleep_starts_no_inhibitor_and_raises_no_alert() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let holds: &[&str] = &["sh", "-c", "$0"];
    let config = fixture.agents.config.current();
    let hold = update(daemon, Hold::Released, (true, true), &config, holds).await;
    assert!(matches!(hold, Hold::Released));
    let hold = Hold::Failed(Arc::new(Config::default()));
    let hold = update(daemon, hold, (true, true), &config, holds).await;
    assert!(matches!(hold, Hold::Failed(_)));
    // One held before the sleep stays, and ends once no longer wanted.
    let hold = update(daemon, Hold::Released, (true, false), &config, holds).await;
    let hold = update(daemon, hold, (true, true), &config, holds).await;
    assert!(matches!(hold, Hold::Held(_)));
    let hold = update(daemon, hold, (false, true), &config, holds).await;
    assert!(matches!(hold, Hold::Released));
    // One the suspend ended starts again once the machine woke.
    let error = anyhow::anyhow!("the operation is already running");
    let hold = lost(daemon, error, config, true).await;
    assert!(matches!(hold, Hold::Released));
    assert!(fixture.recorded.notified.lock().unwrap().is_empty());
}
