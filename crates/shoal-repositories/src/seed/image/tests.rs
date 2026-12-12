use super::*;
use crate::stand_in::containers::NoRuntime;

fn runtime() -> JobRuntime {
    JobRuntime {
        runtime: shoal_protocol::containers::ContainerRuntime::Podman,
        docker_host: "unix:///run/user/1000/podman/podman.sock".into(),
        mode: shoal_daemon_base::containers::RuntimeMode::Rootless,
    }
}

#[tokio::test]
async fn a_failed_pull_keeps_the_image_the_runtime_has() {
    let local = Some("sha256:local".to_owned());
    let kept = pulled_id(&NoRuntime, &runtime(), "rust:1.85", local.clone()).await;
    assert_eq!(kept.unwrap(), local);
    let missing = pulled_id(&NoRuntime, &runtime(), "rust:1.85", None).await;
    assert!(missing.is_err(), "{missing:?}");
}

#[test]
fn an_image_is_pulled_again_once_its_interval_passed() {
    let now = Instant::now() + 2 * PULL_INTERVAL;
    assert!(pull_due(None, now));
    assert!(!pull_due(Some(now - PULL_INTERVAL / 2), now));
    assert!(pull_due(Some(now - PULL_INTERVAL), now));
}
