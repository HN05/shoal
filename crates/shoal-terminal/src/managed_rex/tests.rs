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
    let cache = root.path();
    let (release, bytes) = fixture();
    let dest = cache.join(&release.binary);
    fs::create_dir_all(dest.join(".unfinished")).unwrap();
    fs::write(dest.join(".unfinished/rex"), b"partial").unwrap();
    let barrier = tokio::sync::Barrier::new(2);
    let install = || {
        stage(cache, &release, async {
            barrier.wait().await;
            Ok(bytes.clone())
        })
    };
    let (first, second) = tokio::join!(install(), install());
    let binary = first.unwrap();
    assert_eq!(second.unwrap(), binary);
    assert_eq!(fs::read(&binary).unwrap(), b"new");
    assert_eq!(
        stage(cache, &release, async { panic!("cache miss") })
            .await
            .unwrap(),
        binary
    );
    fs::write(&binary, b"corrupt").unwrap();
    let error = select(cache, Server::Stopped, &release, offline())
        .await
        .unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("offline") && text.contains("retry"), "{text}");
}

#[tokio::test]
async fn update_preserves_live_server_and_selects_pin_after_exit() {
    let root = tempfile::tempdir().unwrap();
    let cache = root.path();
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
    let action = select(cache, running(), &release, offline()).await.unwrap();
    assert!(
        matches!(
            action,
            Action::Reuse {
                staging_error: Some(_)
            }
        ),
        "{action:?}"
    );
    let action = select(cache, Server::Stopped, &release, async { Ok(vec![]) })
        .await
        .unwrap();
    assert!(
        matches!(&action, Action::Start { binary, staging_error: Some(_) } if binary == &old),
        "{action:?}"
    );
    let action = select(cache, running(), &release, async { Ok(bytes) })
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
    let action = select(cache, Server::Stopped, &release, offline())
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
