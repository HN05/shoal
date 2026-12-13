use std::sync::Arc;

use shoal_core::config::Config;
use shoal_daemon_base::alerts::AlertKind;

use super::*;
use crate::stand_in::Fixture;

/// Granted at once, it runs the command it is given until the daemon's
/// input closes.
fn holds(_: Lock) -> &'static [&'static str] {
    &["sh", "-c", "exec \"$@\"", "inhibitor"]
}

fn missing(_: Lock) -> &'static [&'static str] {
    &["/nonexistent/shoal-inhibitor"]
}

/// The process of a held inhibitor.
fn pid(hold: &Hold) -> String {
    let Some((inhibitor, _)) = &hold.held else {
        panic!("the inhibitor did not start");
    };
    inhibitor.child.id().unwrap().to_string()
}

/// A hold whose full lock failed under `config`.
fn failed_under(config: &Arc<Config>) -> Hold {
    Hold {
        held: None,
        failed: Some((config.clone(), Lock::Full)),
    }
}

fn exited(pid: &str) -> bool {
    let alive = std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    !alive.success()
}

#[tokio::test]
async fn a_failed_inhibitor_is_retried_under_another_config_or_lock() {
    let fixture = Fixture::new().await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    let config = fixture.agents.config.current();
    let hold = failed_under(&config);
    let hold = update(agents, daemon, hold, (Lock::Full, false), &config, holds).await;
    assert!(hold.failed.is_some() && hold.lock() == Lock::None);
    let hold = update(agents, daemon, hold, (Lock::Lid, false), &config, holds).await;
    assert_eq!(hold.lock(), Lock::Lid);
    let hold = failed_under(&config);
    let reloaded = Arc::new(Config::default());
    let hold = update(agents, daemon, hold, (Lock::Full, false), &reloaded, holds).await;
    assert_eq!(hold.lock(), Lock::Full);
    let hold = update(agents, daemon, hold, (Lock::None, false), &reloaded, holds).await;
    assert!(hold.held.is_none() && hold.failed.is_none());
    // A failure to start notifies and waits for the next config.
    let hold = update(
        agents,
        daemon,
        hold,
        (Lock::Full, false),
        &reloaded,
        missing,
    )
    .await;
    assert!(hold.failed(Lock::Full, &reloaded));
    let notified = fixture.recorded.notified.lock().unwrap();
    assert_eq!(notified[0].0, AlertKind::KeepAwakeFailed);
}

#[tokio::test]
async fn a_released_inhibitor_has_exited() {
    let fixture = Fixture::new().await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    let config = fixture.agents.config.current();
    let wanted = (Lock::Full, false);
    let hold = update(agents, daemon, Hold::default(), wanted, &config, holds).await;
    let pid = pid(&hold);
    let hold = update(agents, daemon, hold, (Lock::None, false), &config, holds).await;
    assert!(hold.held.is_none() && hold.failed.is_none());
    assert!(exited(&pid), "the inhibitor {pid} still runs");
}

#[tokio::test]
async fn a_changed_lock_replaces_the_one_held() {
    let fixture = Fixture::new().await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    let config = fixture.agents.config.current();
    let wanted = (Lock::Lid, false);
    let hold = update(agents, daemon, Hold::default(), wanted, &config, holds).await;
    let lid = pid(&hold);
    let hold = update(agents, daemon, hold, (Lock::Full, false), &config, holds).await;
    assert_eq!(hold.lock(), Lock::Full);
    assert_ne!(pid(&hold), lid);
    assert!(exited(&lid), "the lid lock {lid} still runs");
}

#[tokio::test]
async fn a_sleep_starts_no_inhibitor_and_raises_no_alert() {
    let fixture = Fixture::new().await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    let config = fixture.agents.config.current();
    let hold = update(
        agents,
        daemon,
        Hold::default(),
        (Lock::Full, true),
        &config,
        holds,
    )
    .await;
    assert!(hold.held.is_none() && hold.failed.is_none());
    let hold = failed_under(&Arc::new(Config::default()));
    let hold = update(agents, daemon, hold, (Lock::Full, true), &config, holds).await;
    assert!(hold.failed.is_some() && hold.lock() == Lock::None);
    // One held before the sleep stays, and ends once none is wanted.
    let hold = update(
        agents,
        daemon,
        Hold::default(),
        (Lock::Lid, false),
        &config,
        holds,
    )
    .await;
    let hold = update(agents, daemon, hold, (Lock::Full, true), &config, holds).await;
    assert_eq!(hold.lock(), Lock::Lid);
    let hold = update(agents, daemon, hold, (Lock::None, true), &config, holds).await;
    assert!(hold.held.is_none() && hold.failed.is_none());
    // One the suspend ended starts again once the machine woke.
    let hold = update(agents, daemon, hold, (Lock::Full, false), &config, holds).await;
    let error = anyhow::anyhow!("the operation is already running");
    let hold = lost(agents, daemon, (hold, error), config, true).await;
    assert!(hold.held.is_none() && hold.failed.is_none());
    assert!(fixture.recorded.notified.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_lock_that_fails_to_replace_another_leaves_it_held() {
    let fixture = Fixture::new().await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    let config = fixture.agents.config.current();
    let hold = update(
        agents,
        daemon,
        Hold::default(),
        (Lock::Lid, false),
        &config,
        holds,
    )
    .await;
    let lid = pid(&hold);
    let hold = update(agents, daemon, hold, (Lock::Full, false), &config, missing).await;
    assert_eq!(hold.lock(), Lock::Lid);
    assert_eq!(pid(&hold), lid);
    // It waits for a change instead of retrying, and notified once.
    let hold = update(agents, daemon, hold, (Lock::Full, false), &config, missing).await;
    assert!(hold.failed(Lock::Full, &config));
    assert_eq!(fixture.recorded.notified.lock().unwrap().len(), 1);
    // Once the lock held is wanted again, the next change retries.
    let hold = update(agents, daemon, hold, (Lock::Lid, false), &config, holds).await;
    let hold = update(agents, daemon, hold, (Lock::Full, false), &config, holds).await;
    assert_eq!(hold.lock(), Lock::Full);
    hold.release().await;
}
