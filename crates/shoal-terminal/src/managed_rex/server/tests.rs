use super::*;
use crate::managed_rex::{PROGRAM, release, stage};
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
    verify_bundle(&binary).await?;
    let endpoint = Endpoint {
        binary,
        socket: root.join("control"),
    };
    let env = Environment::default().with([
        ("HOME", root.as_os_str()),
        ("PATH", "/bin:/usr/bin".as_ref()),
        ("SHELL", "/bin/sh".as_ref()),
        ("REX_SERVER", "/personal".as_ref()),
    ]);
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

struct Disposable<'a>(&'a Endpoint);

impl Drop for Disposable<'_> {
    fn drop(&mut self) {
        if self.0.socket.exists() {
            let output = std::process::Command::new(&self.0.binary)
                .env_clear()
                .env("HOME", self.0.socket.parent().unwrap())
                .args(["--autostart=false", "--server"])
                .arg(&self.0.socket)
                .args(["server", "stop"])
                .output();
            let _ = shoal_subprocess::checked_output("rex server stop", output);
        }
    }
}

async fn request(endpoint: &Endpoint, args: &[&str]) -> Result<Vec<u8>> {
    let mut command = Command::new(&endpoint.binary);
    command
        .env_clear()
        .env("HOME", endpoint.socket.parent().unwrap())
        .args(["--autostart=false", "--server"])
        .arg(&endpoint.socket)
        .args(args);
    let output = Run::new(command)
        .timeout(Duration::from_secs(30))
        .checked()
        .await?;
    Ok(output.stdout)
}

async fn disposable_binary(
    root: &Path,
    archive: Option<&std::ffi::OsStr>,
) -> Result<Option<PathBuf>> {
    let cache = root.join("releases");
    let Some(archive) = archive else {
        return installed_fixture(&cache);
    };
    let release = release::pinned()?;
    let download = async {
        if archive == "download" {
            let client = Client::new(&shoal_http::Proxies::default())?;
            release::download(&client, &release.url).await
        } else {
            Ok(fs::read(archive)?)
        }
    };
    stage(&cache, &release, download).await.map(Some)
}

#[cfg(not(target_os = "macos"))]
fn installed_fixture(cache: &Path) -> Result<Option<PathBuf>> {
    let Some(binary) =
        crate::fsutil::executables::find_executable("rex".as_ref(), crate::env::inherited_path())
    else {
        return Ok(None);
    };
    let bytes = fs::read(binary)?;
    let hash = hex::encode(Sha256::digest(&bytes));
    let destination = cache.join(&hash);
    fs::create_dir_all(&destination)?;
    let work = tempfile::tempdir_in(&destination)?;
    fs::write(work.path().join(PROGRAM), bytes)?;
    crate::managed_rex::publish(work.path(), &destination, &hash, &release::Package::Tar)?;
    Ok(Some(destination.join(PROGRAM)))
}

#[cfg(target_os = "macos")]
fn installed_fixture(cache: &Path) -> Result<Option<PathBuf>> {
    let bundle = Path::new("/Applications/Rex.app/Contents/Helpers/Rex Server.rex");
    if !bundle.is_dir() {
        return Ok(None);
    }
    let hash = hex::encode(Sha256::digest(fs::read(bundle.join("Contents/MacOS/rex"))?));
    let destination = cache.join(hash);
    fs::create_dir_all(&destination)?;
    let copy = std::process::Command::new("/usr/bin/ditto")
        .env_clear()
        .arg(bundle)
        .arg(destination.join("Rex Server.app"))
        .output();
    shoal_subprocess::checked_output("copy Rex Server bundle", copy)?;
    Ok(Some(destination.join(PROGRAM)))
}

#[cfg(target_os = "macos")]
async fn verify_bundle(binary: &Path) -> Result<()> {
    let bundle = crate::managed_rex::release_dir(binary)?.join("Rex Server.app");
    let mut command = Command::new("/usr/bin/codesign");
    command
        .env_clear()
        .args(["--verify", "--strict", "--verbose=4"])
        .arg(bundle);
    Run::new(command)
        .timeout(Duration::from_secs(60))
        .checked()
        .await?;
    Ok(())
}
