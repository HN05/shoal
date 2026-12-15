use super::*;
use sha2::{Digest, Sha256};
use shoal_subprocess::checked_output;
use std::process::Command;

fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn fixture() -> (Release, Vec<u8>) {
    let root = tempfile::tempdir().unwrap();
    let mut tool;
    #[cfg(target_os = "macos")]
    {
        let server = root
            .path()
            .join("image/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS");
        fs::create_dir_all(&server).unwrap();
        fs::write(server.join("rex"), b"new").unwrap();
        tool = Command::new("hdiutil");
        tool.args(["create", "-srcfolder", "image", release::PACKAGE]);
    }
    #[cfg(not(target_os = "macos"))]
    {
        fs::write(root.path().join("rex"), b"new").unwrap();
        tool = Command::new("tar");
        tool.args(["-czf", release::PACKAGE, "rex"]);
    }
    checked_output(
        "package Rex fixture",
        tool.current_dir(root.path()).output(),
    )
    .unwrap();
    let bytes = fs::read(root.path().join(release::PACKAGE)).unwrap();
    (
        Release {
            compatible: vec![],
            url: "https://example.invalid/rex".into(),
            archive: hash(&bytes),
            binary: hash(b"new"),
        },
        bytes,
    )
}

async fn offline() -> Result<Vec<u8>> {
    anyhow::bail!("offline")
}

#[tokio::test]
async fn interrupted_install_and_concurrent_retries_publish_one_verified_path() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path();
    let cache = state.join("rex/releases");
    let (release, bytes) = fixture();
    let dest = cache.join(&release.binary);
    fs::create_dir_all(dest.join(".unfinished")).unwrap();
    fs::write(dest.join(".unfinished/rex"), b"partial").unwrap();
    let barrier = tokio::sync::Barrier::new(2);
    let install = || {
        stage(&cache, &release, async {
            barrier.wait().await;
            Ok(bytes.clone())
        })
    };
    let (first, second) = tokio::join!(install(), install());
    let binary = first.unwrap();
    assert_eq!(second.unwrap(), binary);
    assert_eq!(fs::read(&binary).unwrap(), b"new");
    assert_eq!(
        stage(&cache, &release, async { panic!("cache miss") })
            .await
            .unwrap(),
        binary
    );
    fs::write(&binary, b"corrupt").unwrap();
    let error = select(state, Server::Stopped, &release, offline())
        .await
        .unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("offline") && text.contains("retry"), "{text}");
}

#[tokio::test]
async fn update_preserves_live_server_and_selects_pin_after_exit() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path();
    let cache = state.join("rex/releases");
    let (mut release, bytes) = fixture();
    let previous = hash(b"old");
    let old = cache.join(&previous).join("rex");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(&old, b"old").unwrap();
    fs::set_permissions(&old, fs::Permissions::from_mode(0o700)).unwrap();
    release.compatible.push(previous);
    let running = || Server::Running {
        api_revision: API_REVISION,
    };
    let action = select(state, running(), &release, offline()).await.unwrap();
    assert!(
        matches!(
            action,
            Action::Reuse {
                staging_error: Some(_)
            }
        ),
        "{action:?}"
    );
    let action = select(state, Server::Stopped, &release, async { Ok(vec![]) })
        .await
        .unwrap();
    assert!(
        matches!(&action, Action::Start { binary, staging_error: Some(_) } if binary == &old),
        "{action:?}"
    );
    let action = select(state, running(), &release, async { Ok(bytes) })
        .await
        .unwrap();
    assert!(
        matches!(
            action,
            Action::Reuse {
                staging_error: None
            }
        ),
        "{action:?}"
    );
    let action = select(state, Server::Stopped, &release, offline())
        .await
        .unwrap();
    assert!(
        matches!(&action, Action::Start { binary, staging_error: None } if fs::read(binary).unwrap() == b"new"),
        "{action:?}"
    );
    assert_eq!(fs::read(old).unwrap(), b"old");
}

#[tokio::test]
async fn incompatible_server_reports_revision_before_downloading() {
    let root = tempfile::tempdir().unwrap();
    let server = Server::Running { api_revision: 20 };
    let error = select(root.path(), server, &release::pinned().unwrap(), async {
        panic!("unexpected download")
    })
    .await
    .unwrap_err()
    .to_string();
    assert!(error.contains("revision 20"), "{error}");
}

#[tokio::test]
async fn independent_state_directories_leave_personal_rex_untouched() {
    let home = tempfile::tempdir().unwrap();
    let personal = home.path().join("bin/rex");
    fs::create_dir(home.path().join("bin")).unwrap();
    fs::write(&personal, b"new").unwrap();
    fs::set_permissions(&personal, fs::Permissions::from_mode(0o700)).unwrap();
    let (release, bytes) = fixture();
    let first = home.path().join("first");
    let second = home.path().join("second");
    let expected = first.join("rex/releases").join(&release.binary).join("rex");
    fs::create_dir_all(expected.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&personal, &expected).unwrap();

    for state in [&first, &second] {
        let action = select(state, Server::Stopped, &release, async {
            Ok(bytes.clone())
        })
        .await
        .unwrap();
        let Action::Start { binary, .. } = action else {
            panic!("{action:?}")
        };
        assert!(binary.starts_with(state), "{binary:?}");
        assert_eq!(fs::read(binary).unwrap(), b"new");
    }
    assert_eq!(fs::read(&personal).unwrap(), b"new");
    fs::write(personal, b"personal update").unwrap();
    assert_eq!(fs::read(expected).unwrap(), b"new");
}

#[tokio::test]
async fn wrong_archive_checksum_rejects_a_valid_package() {
    let (mut release, bytes) = fixture();
    release.archive = hash(b"other package");
    rejects_checksum(&release, bytes, &release.archive).await;
}

#[tokio::test]
async fn wrong_binary_checksum_rejects_a_verified_package() {
    let (mut release, bytes) = fixture();
    release.binary = hash(b"other executable");
    rejects_checksum(&release, bytes, &release.binary).await;
}

async fn rejects_checksum(release: &Release, bytes: Vec<u8>, expected: &str) {
    let cache = tempfile::tempdir().unwrap();
    let error = stage(cache.path(), release, async { Ok(bytes) })
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("checksum mismatch") && error.contains(expected),
        "{error}"
    );
    let binary = cache.path().join(&release.binary).join("rex");
    assert!(!binary.try_exists().unwrap(), "{binary:?}");
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn offline_retry_detaches_an_interrupted_install() {
    let root = tempfile::tempdir().unwrap();
    let cache = root.path().join("cache");
    let (release, bytes) = fixture();
    fs::write(root.path().join(release::PACKAGE), bytes).unwrap();
    image::interrupt(&cache, root.path()).unwrap();
    let mounted = cache.join("volume/Rex.app");
    assert!(mounted.exists(), "{mounted:?}");
    let error = stage(&cache, &release, offline()).await.unwrap_err();
    assert_eq!(error.to_string(), "offline");
    assert!(!mounted.exists(), "{mounted:?}");
    assert!(!cache.join(release::PACKAGE).exists(), "{cache:?}");
}

#[test]
fn surviving_helper_holds_install_lock_until_exit() -> Result<()> {
    use std::{
        fs::{File, TryLockError},
        io::{Read, Write},
        os::{fd::OwnedFd, unix::net::UnixStream},
    };
    let root = tempfile::tempdir()?;
    let path = root.path().join("lock");
    let lock = File::create_new(&path)?;
    lock.lock()?;
    let (mut control, child) = UnixStream::pair()?;
    let mut helper = {
        let mut command = Command::new("/bin/sh");
        inherit_lock(&mut command, &lock)?;
        command
            .args(["-c", "exec 3<&0; printf R; read -r line <&2"])
            .stdout(OwnedFd::from(child.try_clone()?))
            .stderr(OwnedFd::from(child))
            .spawn()?
    };
    drop(lock);
    let mut ready = [0];
    control.read_exact(&mut ready)?;
    assert_eq!(ready, [b'R']);
    let contender = File::open(path)?;
    let attempt = contender.try_lock();
    control.write_all(b"done\n")?;
    let status = helper.wait()?;
    assert!(status.success(), "{status}");
    assert!(
        matches!(attempt, Err(TryLockError::WouldBlock)),
        "{attempt:?}"
    );
    contender.try_lock()?;
    Ok(())
}
