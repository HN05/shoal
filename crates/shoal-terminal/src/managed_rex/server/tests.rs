use super::*;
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

#[tokio::test]
async fn a_live_lock_with_no_socket_refuses_a_second_start() -> Result<()> {
    let state = directory();
    let root = state.path().join("rex");
    let script = "#!/bin/sh\necho unreachable >&2\nexit 4\n";
    let hash = hex::encode(Sha256::digest(script));
    install_test_script(root.join("releases").join(&hash).join("rex"), script);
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
        text.contains("still holds") && text.contains("unreachable"),
        "{text}"
    );
    Ok(())
}

#[tokio::test]
async fn a_failed_start_releases_the_lock_and_reports_the_server_error() -> Result<()> {
    let state = directory();
    let root = state.path().join("rex");
    let binary = root.join("releases/test/rex");
    install_test_script(
        &binary,
        "#!/bin/sh\necho 'cannot load config' >&2\nexit 1\n",
    );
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
    let Some(binary) = installed_rex() else {
        eprintln!("skipped: Rex is not installed");
        return Ok(());
    };
    let dir = directory();
    let root = &dir.path().join("rex");
    let hash = hex::encode(Sha256::digest(fs::read(&binary)?));
    let cached = root.join("releases").join(hash).join("rex");
    fs::create_dir_all(cached.parent().unwrap())?;
    fs::copy(binary, &cached)?;
    let endpoint = Endpoint {
        binary: cached,
        socket: root.join("control"),
    };
    let env = Environment::default().with([
        ("HOME", root.as_os_str()),
        ("PATH", "/bin:/usr/bin".as_ref()),
        ("SHELL", "/bin/sh".as_ref()),
        ("REX_SERVER", "/personal".as_ref()),
    ]);
    let Claim::Stopped(lock) = claim(root)? else {
        panic!("fresh directory")
    };
    let plan = launch::Planned::new(&endpoint, lock).await?;
    let revision = plan.start(root, &env).await?;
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
    let reconnect = || {
        connect_with(dir.path(), &env, async |server| {
            let Server::Running { api_revision } = server else {
                panic!("the session should keep the server running")
            };
            assert_eq!(api_revision, revision);
            Ok(Action::Reuse {
                staging_error: None,
            })
        })
    };
    let (first, second) = tokio::try_join!(reconnect(), reconnect())?;
    assert_eq!(first, endpoint);
    assert_eq!(second, endpoint);
    assert!(matches!(claim(root)?, Claim::Running(_)));
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        endpoint.socket.metadata()?.permissions().mode() & 0o777,
        0o600
    );
    request(&endpoint, &["session", "kill", session]).await?;
    let lock = lock_file(&root.join("server.lock"))?;
    tokio::time::timeout(
        Duration::from_secs(90),
        tokio::task::spawn_blocking(move || lock.lock()),
    )
    .await???;
    Ok(())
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

fn installed_rex() -> Option<PathBuf> {
    let found =
        crate::fsutil::executables::find_executable("rex".as_ref(), crate::env::inherited_path());
    #[cfg(target_os = "macos")]
    let found = found.or_else(|| {
        let helper = PathBuf::from(
            "/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex",
        );
        helper.is_file().then_some(helper)
    });
    found
}
