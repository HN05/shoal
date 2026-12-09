use std::time::Duration;

use super::*;
use crate::repository::{Selector, select};

fn repository(id: &str, path: &str, name: Option<&str>) -> crate::model::Repository {
    crate::model::Repository {
        id: id.into(),
        number: 1.into(),
        path: path.into(),
        source: format!("https://example.test/team/{id}"),
        last_used: 0,
        name: name.map(str::to_owned),
        workspaces_dir: format!("/tmp/shoal/{id}").into(),
        contribution: false,
        shared_url: None,
    }
}

#[tokio::test]
async fn source_lookup_keeps_urls_and_reads_only_origin_from_checkouts() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    crate::git::run(path, &["init", "--quiet", "--template="])
        .await
        .unwrap();
    let source = path.to_str().unwrap();
    assert_eq!(origins().source_url(source).await.unwrap(), None);
    crate::git::run(
        path,
        &["remote", "add", "upstream", "https://other.test/a/b"],
    )
    .await
    .unwrap();
    assert_eq!(origin_url(path).await.unwrap(), None);

    let url = "ssh://git@example.com:2222/team/Repo.git";
    crate::git::run(path, &["remote", "add", "origin", url])
        .await
        .unwrap();
    assert_eq!(origin_url(path).await.unwrap().as_deref(), Some(url));
    assert_eq!(
        origins().source_url(source).await.unwrap().as_deref(),
        Some(url)
    );
    assert_eq!(
        origins().identity(source).await.unwrap(),
        origins().identity(url).await.unwrap()
    );
    assert_eq!(
        origins().source_url(url).await.unwrap().as_deref(),
        Some(url)
    );

    let missing = path.join("missing");
    assert!(origin_url(&missing).await.is_err());
    let missing = missing.to_str().unwrap();
    assert_eq!(
        origins().source_url(missing).await.unwrap().as_deref(),
        Some(missing)
    );
}

#[tokio::test]
async fn one_operation_reads_a_checkouts_origin_once() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    crate::git::run(path, &["init", "--quiet", "--template="])
        .await
        .unwrap();
    let first = "https://example.test/team/first";
    crate::git::run(path, &["remote", "add", "origin", first])
        .await
        .unwrap();
    let source = path.to_str().unwrap();
    let operation = origins();
    let read = operation.identity(source).await.unwrap();
    assert_eq!(read, origins().identity(first).await.unwrap());
    let second = "https://example.test/team/second";
    crate::git::run(path, &["remote", "set-url", "origin", second])
        .await
        .unwrap();
    assert_eq!(operation.identity(source).await.unwrap(), read);
    assert_eq!(
        origins().identity(source).await.unwrap(),
        origins().identity(second).await.unwrap()
    );
}

// macOS filesystems reject non-UTF-8 directory names.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn origin_lookup_accepts_non_utf8_checkout_paths() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(OsStr::from_bytes(b"repo-\xff"));
    std::fs::create_dir(&path).unwrap();
    crate::git::run(&path, &["init", "--quiet", "--template="])
        .await
        .unwrap();
    let url = "git@example.com:team/repo.git";
    crate::git::run(&path, &["remote", "add", "origin", url])
        .await
        .unwrap();
    let remote = origin_url(&path).await.unwrap().unwrap();
    let forge = crate::forge::ForgeRepo::parse(&remote).unwrap();
    let item = |kind| crate::forge::items::reference::ItemRef::numbered(&forge, kind, 178);
    use crate::forge::items::link::LinkKind;
    assert_eq!(
        item(LinkKind::Issue).unwrap().url(),
        "https://example.com/team/repo/issues/178"
    );
    assert_eq!(
        item(LinkKind::Pr).unwrap().url(),
        "https://example.com/team/repo/pulls/178"
    );
}

#[tokio::test]
async fn a_local_origin_path_selects_the_checkout_cloned_from_it() {
    let temp = tempfile::tempdir().unwrap();
    let origin = temp.path().join("origin.git");
    let checkout = temp.path().join("checkout");
    crate::git::run(temp.path(), &["init", "--quiet", "--bare", "origin.git"])
        .await
        .unwrap();
    crate::git::run(
        temp.path(),
        &["clone", "--quiet", origin.to_str().unwrap(), "checkout"],
    )
    .await
    .unwrap();
    let mut other = repository("other", "/tmp/missing-checkout", None);
    other.source = "/tmp/missing-checkout".into();
    let mut cloned = repository("cloned", checkout.to_str().unwrap(), None);
    cloned.source = checkout.to_str().unwrap().into();
    let repositories = [other, cloned];
    let selector = Selector::Path {
        value: origin.to_str().unwrap().into(),
        path: std::fs::canonicalize(&origin).unwrap(),
    };
    let selected = select(&repositories, selector, &origins()).await;
    assert_eq!(selected.unwrap().id, "cloned");
}

/// An origin read that waits, as on a volume whose file access stalls,
/// gives no origin once its limit passes, and holds no runtime thread
/// meanwhile, which would keep the limit from ending it.
#[tokio::test(start_paused = true)]
async fn an_origin_read_that_waits_ends_at_its_limit() {
    use rustix::{
        fs::{Mode, OFlags},
        io::Errno,
    };

    let temp = tempfile::tempdir().unwrap();
    let checkout = crate::test_support::repository(temp.path(), "stalled");
    // Opening a FIFO for reading waits for a writer, and reading it then
    // waits for the writer's data, as file access waits on a volume that
    // stopped answering.
    let config = checkout.join(".git/config");
    std::fs::remove_file(&config).unwrap();
    crate::test_support::make_fifo(&config);

    let source = checkout.to_str().unwrap().to_owned();
    let read = tokio::spawn(async move { origins().identity_in_time(&source).await });
    // A writer opens only once the read waits for one. Held open without
    // data, it keeps the read waiting, and dropping it, on any exit, lets
    // the read end so the runtime can shut down.
    let mut tries = 0;
    let _writer = loop {
        match rustix::fs::open(&config, OFlags::WRONLY | OFlags::NONBLOCK, Mode::empty()) {
            Ok(writer) => break writer,
            Err(Errno::NXIO) if tries < 6000 => {
                tries += 1;
                tokio::task::yield_now().await;
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("the origin read never waited on its config: {error}"),
        }
    };
    tokio::time::advance(Duration::from_secs(60)).await;
    assert_eq!(read.await.unwrap(), None);
}
