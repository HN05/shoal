mod client;

use super::*;
use crate::managed_rex::PROGRAM;
use crate::managed_rex::fixture::{self, Disposable, disposable_binary, request};
use sha2::{Digest, Sha256};
use shoal_core::test_support::install_test_script;
use std::os::unix::net::UnixListener;

fn directory() -> tempfile::TempDir {
    tempfile::tempdir_in("/tmp").unwrap()
}

#[tokio::test]
async fn only_a_refused_socket_can_be_replaced() -> Result<()> {
    let root = directory();
    let socket = root.path().join("control");
    assert!(!stale(&socket).await?);
    let listener = UnixListener::bind(&socket)?;
    assert!(stale(&socket).await.is_err());
    drop(listener);
    assert!(stale(&socket).await?);
    let file = root.path().join("file");
    fs::write(&file, "other data")?;
    assert!(stale(&file).await.is_err());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_slow_bundle_launch_can_bind_after_the_request_deadline() -> Result<()> {
    let root = directory();
    let socket = root.path().join("control");
    let bind = async {
        tokio::time::sleep(Duration::from_secs(45)).await;
        UnixListener::bind(&socket)
    };
    let (ready, listener) = tokio::join!(launch::wait_for_bundle_launch(&socket), bind);
    let _listener = listener?;
    ready
}

#[tokio::test(start_paused = true)]
async fn a_bundle_that_never_binds_reports_the_missing_socket() {
    let root = directory();
    let socket = root.path().join("control");
    let error = launch::wait_for_bundle_launch(&socket).await.unwrap_err();
    let text = error.to_string();
    assert!(text.contains(socket.to_str().unwrap()), "{text}");
}

#[tokio::test]
async fn a_live_lock_with_no_socket_refuses_a_second_start() -> Result<()> {
    let state = directory();
    let root = state.path().join("rex");
    let script = "#!/bin/sh\necho unexpected status call >&2\nexit 4\n";
    let hash = hex::encode(Sha256::digest(script));
    install_test_script(root.join("releases").join(&hash).join(PROGRAM), script);
    let lock = lock_file(&root.join("server.lock"))?;
    lock.lock()?;
    fs::write(root.join("server.lock"), hash)?;
    let error = connect_with(state.path(), &Environment::default(), async |_| {
        panic!("an unreachable server cannot select a release")
    })
    .await
    .unwrap_err();
    let text = format!("{error:#}");
    assert!(
        text.contains("still holds") && text.contains("missing Rex control socket"),
        "{text}"
    );
    Ok(())
}

#[tokio::test]
async fn a_failed_start_releases_the_lock_and_reports_the_server_error() -> Result<()> {
    let state = directory();
    let root = state.path().join("rex");
    let binary = root.join("releases/test").join(PROGRAM);
    fs::create_dir_all(binary.parent().unwrap())?;
    std::os::unix::fs::symlink("/bin/sh", &binary)?;
    let script = "echo 'cannot load config' >&2\nexit 1\n";
    fs::write(root.join("server"), script)?;
    let error = connect_with(state.path(), &Environment::default(), async |_| {
        Ok(Action::Start {
            binary,
            staging_error: None,
        })
    })
    .await
    .unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("cannot load config"), "{text}");
    assert!(matches!(claim(&root)?, Claim::Stopped(_)));
    Ok(())
}

#[test]
fn status_rejects_an_extra_listener() {
    let status: Status = serde_json::from_str(
        r#"{"api_revision":31,"exit_empty":true,"listeners":[
        {"transport":"unix","addresses":["/rex/control"]},
        {"transport":"tcp","addresses":["localhost:8000"]}]}"#,
    )
    .unwrap();
    assert!(status.revision(Path::new("/rex/control")).is_err());
}

#[tokio::test]
async fn a_disposable_server_holds_the_lock_until_its_last_session_ends() -> Result<()> {
    let dir = directory();
    let state = dir.path().canonicalize()?;
    let root = &state.join("rex");
    let archive = std::env::var_os("SHOAL_TEST_REX_ARCHIVE");
    let Some(binary) = disposable_binary(root, archive.as_deref()).await? else {
        eprintln!("skipped: install Rex or set SHOAL_TEST_REX_ARCHIVE to the pinned archive");
        return Ok(());
    };
    #[cfg(target_os = "macos")]
    fixture::verify_bundle(&binary).await?;
    let endpoint = Endpoint {
        binary,
        socket: root.join("control"),
    };
    let env = fixture::environment(root);
    let _cleanup = Disposable(&endpoint);
    let starts = std::cell::Cell::new(0);
    let connect = || {
        connect_with(&state, &env, async |server| {
            Ok(match server {
                Server::Stopped => {
                    starts.set(starts.get() + 1);
                    Action::Start {
                        binary: endpoint.binary.clone(),
                        staging_error: None,
                    }
                }
                Server::Running { .. } => Action::Reuse {
                    staging_error: None,
                },
            })
        })
    };
    let (first, second) = tokio::try_join!(connect(), connect())?;
    assert_eq!(first, second);
    assert_eq!(first.0, endpoint);
    if archive.is_some() {
        assert_eq!(first.1, API_REVISION);
    }
    assert_eq!(starts.get(), 1);
    let output = request(
        &endpoint,
        &[
            "new",
            "manual",
            "--json",
            "--shell=none",
            "--",
            "/bin/sleep",
            "60",
        ],
    )
    .await?;
    let output: serde_json::Value = serde_json::from_slice(&output)?;
    let session = output["session_id"].as_str().unwrap();
    let (again, revision) = connect().await?;
    assert_eq!(again, endpoint);
    assert_eq!(revision, first.1);
    assert_eq!(starts.get(), 1);
    let server = crate::sessions::rex::Rex::managed(again)?;
    server.ensure_supported().await?;
    let record = root.join("group.id");
    let group = server.managed_session("manual", &record).await?;
    assert_ne!(session, group);
    assert_eq!(server.managed_session("manual", &record).await?, group);
    request(&endpoint, &["session", "kill", &group]).await?;
    let manual = output["initial_windows"][0]["block_ids"][0]
        .as_str()
        .unwrap();
    assert_eq!(server.block(manual).await?.unwrap().session, session);
    assert!(matches!(claim(root)?, Claim::Running(_)));
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        endpoint.socket.metadata()?.permissions().mode() & 0o777,
        0o600
    );
    request(&endpoint, &["session", "kill", session]).await?;
    let lock = lock_file(&root.join("server.lock"))?;
    use backon::{ExponentialBuilder, Retryable};
    let exit_delays = ExponentialBuilder::new()
        .with_min_delay(Duration::from_millis(25))
        .with_max_delay(Duration::from_secs(1))
        .with_max_times(96);
    (|| async { lock.try_lock() }).retry(exit_delays).await?;
    Ok(())
}
