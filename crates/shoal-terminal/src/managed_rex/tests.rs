use super::*;
use sha2::{Digest, Sha256};
use shoal_subprocess::checked_output;
use std::process::Command;

fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn fixture() -> (Release, Vec<u8>) {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("rex"), b"new").unwrap();
    let mut tool = Command::new("tar");
    tool.args(["-czf", "release.tar.gz", "rex"]);
    checked_output(
        "package Rex fixture",
        tool.current_dir(root.path()).output(),
    )
    .unwrap();
    let bytes = fs::read(root.path().join("release.tar.gz")).unwrap();
    (
        Release {
            package: release::Package::Tar,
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
    let old = cache.join(&previous).join(PROGRAM);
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
    let binary = cache
        .path()
        .join(&release.binary)
        .join(release.package.program());
    assert!(!binary.try_exists().unwrap(), "{binary:?}");
}

fn disk_image(length: u64) -> (Release, Vec<u8>) {
    let mut bytes = b"header".to_vec();
    let start = bytes.len();
    bytes.extend(hex::decode("fd377a585a000000ff12d9410200210116000000742fe5a30100067072656669786e0000000117071ea461bb06729e7a010000000000595a").unwrap());
    bytes.extend(hex::decode("fd377a585a000000ff12d9410200210116000000742fe5a301000565777461696c00000000011606c9a57dd506729e7a010000000000595a").unwrap());
    let package = release::Package::DiskImage {
        streams: start..bytes.len(),
        executable: 6..6 + length,
        resources: Vec::new(),
    };
    bytes.extend_from_slice(b"trailer");
    let release = Release {
        package,
        compatible: vec![],
        url: "https://example.invalid/rex.dmg".into(),
        archive: hash(&bytes),
        binary: hash(b"new"),
    };
    (release, bytes)
}

#[tokio::test]
async fn mac_server_crosses_two_compressed_image_blocks() {
    let root = tempfile::tempdir().unwrap();
    let (release, bytes) = disk_image(3);
    let binary = stage(root.path(), &release, async { Ok(bytes) })
        .await
        .unwrap();
    assert_eq!(fs::read(binary).unwrap(), b"new");
}

#[tokio::test]
async fn truncated_disk_image_cannot_publish_a_short_server() {
    let root = tempfile::tempdir().unwrap();
    let (release, bytes) = disk_image(8);
    let error = stage(root.path(), &release, async { Ok(bytes) })
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("truncated"), "{error}");
    assert!(
        !root
            .path()
            .join(&release.binary)
            .join(release.package.program())
            .exists(),
        "{root:?}"
    );
}

#[test]
fn missing_disk_image_streams_fail_before_extraction() {
    let root = tempfile::tempdir().unwrap();
    let (release, _) = disk_image(3);
    let error = release
        .package
        .extract(b"header", root.path())
        .unwrap_err()
        .to_string();
    assert!(error.contains("missing Rex disk image streams"), "{error}");
}

#[tokio::test]
async fn signed_resources_survive_extraction_and_a_damaged_cache_is_repaired() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (mut release, bytes) = disk_image(3);
    let release::Package::DiskImage { resources, .. } = &mut release.package else {
        unreachable!()
    };
    resources.extend([
        release::Resource {
            path: "Rex Server.app/Contents/Info.plist",
            extent: 9..13,
            hash: hash(b"tail"),
        },
        release::Resource {
            path: "Rex Server.app/Contents/_CodeSignature/CodeResources",
            extent: 0..6,
            hash: hash(b"prefix"),
        },
    ]);
    let install = || stage(root.path(), &release, async { Ok(bytes.clone()) });
    let binary = install().await?;
    let dir = root.path().join(&release.binary);
    assert_eq!(binary, dir.join("Rex Server.app/Contents/MacOS/rex"));
    let plist = dir.join("Rex Server.app/Contents/Info.plist");
    assert_eq!(
        fs::read(dir.join("Rex Server.app/Contents/_CodeSignature/CodeResources"))?,
        b"prefix"
    );
    assert_eq!(fs::read(&plist)?, b"tail");
    fs::write(&plist, b"changed")?;
    assert_eq!(install().await?, binary);
    assert_eq!(fs::read(plist)?, b"tail");
    Ok(())
}

#[tokio::test]
async fn wrong_resource_checksum_prevents_publishing_the_executable() {
    let (mut release, bytes) = disk_image(3);
    let release::Package::DiskImage { resources, .. } = &mut release.package else {
        unreachable!()
    };
    let expected = hash(b"other metadata");
    resources.push(release::Resource {
        path: "Rex Server.app/Contents/Info.plist",
        extent: 9..13,
        hash: expected.clone(),
    });
    rejects_checksum(&release, bytes, &expected).await;
}
