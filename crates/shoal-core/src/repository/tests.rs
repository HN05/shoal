use super::*;

fn repository(id: &str, path: &str, name: Option<&str>) -> Repository {
    Repository {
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
async fn typed_name_wins_over_a_colliding_caller_path() {
    for explicit_name in [Some("saldoir-server"), None] {
        let mut repo = repository("registered", "/tmp/registered", explicit_name);
        repo.source = "https://example.test/team/saldoir-server".into();
        let repositories = [repo];
        let selector = Selector::Path {
            value: "saldoir-server".into(),
            path: "/tmp/unrelated/saldoir-server".into(),
        };
        assert_eq!(
            select(&repositories, selector).await.unwrap().id,
            "registered"
        );
    }
}

#[tokio::test]
async fn colliding_name_and_path_are_reported_as_ambiguous() {
    let repositories = [
        repository("named", "/tmp/named", Some("saldoir-server")),
        repository("path", "/tmp/unrelated/saldoir-server", None),
    ];
    let selector = Selector::Path {
        value: "saldoir-server".into(),
        path: "/tmp/unrelated/saldoir-server".into(),
    };
    let error = select(&repositories, selector)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("named") && error.contains("path"), "{error}");
}

#[tokio::test]
async fn ids_and_sources_take_precedence_over_a_colliding_path() {
    let repositories = [
        repository("registered", "/tmp/one", None),
        repository("other", "/tmp/checkout", None),
    ];
    for value in [repositories[0].id.as_str(), &repositories[0].source] {
        let selector = Selector::Path {
            value: value.to_owned(),
            path: "/tmp/checkout".into(),
        };
        assert_eq!(
            select(&repositories, selector).await.unwrap().id,
            "registered"
        );
    }
}

#[tokio::test]
async fn source_lookup_keeps_urls_and_reads_only_origin_from_checkouts() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    git::run(path, &["init", "--quiet", "--template="])
        .await
        .unwrap();
    let source = path.to_str().unwrap();
    assert_eq!(remote_url_from_source(source).await.unwrap(), None);
    git::run(
        path,
        &["remote", "add", "upstream", "https://other.test/a/b"],
    )
    .await
    .unwrap();
    assert_eq!(remote_url_from_path(path).await.unwrap(), None);

    let url = "ssh://git@example.com:2222/team/Repo.git";
    git::run(path, &["remote", "add", "origin", url])
        .await
        .unwrap();
    assert_eq!(
        remote_url_from_path(path).await.unwrap().as_deref(),
        Some(url)
    );
    assert_eq!(
        remote_url_from_source(source).await.unwrap().as_deref(),
        Some(url)
    );
    assert_eq!(
        identity(source).await.unwrap(),
        identity(url).await.unwrap()
    );
    assert_eq!(
        remote_url_from_source(url).await.unwrap().as_deref(),
        Some(url)
    );

    let missing = path.join("missing");
    assert!(remote_url_from_path(&missing).await.is_err());
    let missing = missing.to_str().unwrap();
    assert_eq!(
        remote_url_from_source(missing).await.unwrap().as_deref(),
        Some(missing)
    );
}

#[tokio::test]
async fn one_operation_reads_a_checkouts_origin_once() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    git::run(path, &["init", "--quiet", "--template="])
        .await
        .unwrap();
    let first = "https://example.test/team/first";
    git::run(path, &["remote", "add", "origin", first])
        .await
        .unwrap();
    let source = path.to_str().unwrap();
    let origins = Origins::default();
    let read = origins.identity(source).await.unwrap();
    assert_eq!(read, identity(first).await.unwrap());
    let second = "https://example.test/team/second";
    git::run(path, &["remote", "set-url", "origin", second])
        .await
        .unwrap();
    assert_eq!(origins.identity(source).await.unwrap(), read);
    assert_eq!(
        identity(source).await.unwrap(),
        identity(second).await.unwrap()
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
    git::run(&path, &["init", "--quiet", "--template="])
        .await
        .unwrap();
    let url = "git@example.com:team/repo.git";
    git::run(&path, &["remote", "add", "origin", url])
        .await
        .unwrap();
    let remote = remote_url_from_path(&path).await.unwrap().unwrap();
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

#[test]
fn clone_directory_names_are_readable_single_components() {
    for (source, expected) in [
        (
            "https://example.com/team/saldoir-server.git",
            "saldoir-server",
        ),
        ("git@example.com:team/project.git", "project"),
        (
            "ssh://git@example.com:2222/team/My.Project.git/",
            "My.Project",
        ),
        ("file:///tmp/local repo.git", "local-repo"),
        ("file:///tmp/..", "repository"),
        ("file:///tmp/.git", "repository"),
    ] {
        assert_eq!(directory_name(source), expected);
    }
    assert_eq!(
        directory_name(&format!("https://example.com/{}", "a".repeat(300))).len(),
        64
    );
}

#[test]
fn hosts_drop_credentials_and_paths() {
    assert_eq!(
        host("https://user@example.com/team/repo"),
        Some("example.com")
    );
    assert_eq!(host("git@example.com:team/repo.git"), Some("example.com"));
    assert_eq!(host("/local/checkout"), None);
}

#[test]
fn equivalent_transports_match_without_conflating_hosts_paths_or_ports() {
    let key = url_key("https://example.com/team/Repo.git");
    assert_eq!(key, url_key("git@EXAMPLE.com:team/Repo.git"));
    assert_eq!(key, url_key("ssh://git@example.com/team/Repo/"));
    for other in [
        "https://other.com/team/Repo.git",
        "https://example.com/other/Repo.git",
        "https://example.com/team/repo.git",
        "ssh://git@example.com:2222/team/Repo.git",
    ] {
        assert_ne!(key, url_key(other));
    }
    assert_ne!(url_key("file:///repo.git"), url_key("file:///repo"));
}

#[tokio::test]
async fn a_local_origin_path_selects_the_checkout_cloned_from_it() {
    let temp = tempfile::tempdir().unwrap();
    let origin = temp.path().join("origin.git");
    let checkout = temp.path().join("checkout");
    git::run(temp.path(), &["init", "--quiet", "--bare", "origin.git"])
        .await
        .unwrap();
    git::run(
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
    assert_eq!(select(&repositories, selector).await.unwrap().id, "cloned");
}

#[tokio::test]
async fn an_item_url_is_refused_as_no_repository_and_names_its_repository() {
    let repositories = [repository("shoal", "/tmp/shoal", None)];
    let refusal = |value: &'static str| {
        let repositories = &repositories;
        async move { select(repositories, value).await.unwrap_err() }
    };
    let item = |error: anyhow::Error| {
        let refused = Refusal::cause::<NotRegistered>(&error).unwrap();
        let item = refused.item.as_ref()?;
        Some((item.repository.clone(), item.registered.clone()))
    };
    assert_eq!(
        item(refusal("https://example.test/team/shoal/issues/1211").await),
        Some((
            "https://example.test/team/shoal".to_owned(),
            Some("shoal".to_owned())
        ))
    );
    assert_eq!(
        item(refusal("https://example.test/team/other/pulls/3").await),
        Some(("https://example.test/team/other".to_owned(), None))
    );
    // Registration offers neither, though both are remote URLs.
    assert_eq!(
        registrable(&"https://example.test/team/other/pulls/3".into()),
        None
    );
    let repository = "https://example.test/team/other";
    assert_eq!(registrable(&repository.into()), Some(repository));
    // A repository nested below a group that shares a branch route's name
    // is still a repository.
    let nested = "https://gitlab.com/team/subgroup/tree/project.git";
    assert_eq!(registrable(&nested.into()), Some(nested));
    assert_eq!(item(refusal(nested).await), None);
    // Anything else is still an unregistered repository.
    assert_eq!(item(refusal("missing").await), None);
}

#[tokio::test]
async fn an_id_selects_only_the_repository_with_that_id() {
    let repositories = [
        repository("registered", "/tmp/registered", None),
        repository("other", "/tmp/other", Some("registered-name")),
    ];
    let selected = select(&repositories, Selector::Id("registered".into())).await;
    assert_eq!(selected.unwrap().id, "registered");
    // A name is never read as an ID, nor an ID as a name or path.
    for text in ["registered-name", "/tmp/other"] {
        let missing = select(&repositories, Selector::Id(text.into())).await;
        let reason = crate::refusal::Reason::of(&missing.unwrap_err());
        assert_eq!(reason, Some(crate::refusal::Reason::NotFound));
    }
}

#[tokio::test]
async fn another_machine_s_origin_names_the_registration_with_that_origin() {
    let repositories = [
        repository("one", "/tmp/one", None),
        repository("two", "/tmp/two", None),
    ];
    let origin = identity("https://example.test/team/two").await.unwrap();
    let found = with_origin(&repositories, &origin.unwrap()).await;
    assert_eq!(found.map(|repo| repo.id.as_str()), Some("two"));
    let unknown = identity("https://example.test/team/three").await.unwrap();
    assert!(
        with_origin(&repositories, &unknown.unwrap())
            .await
            .is_none()
    );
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
    use std::os::unix::ffi::OsStrExt;

    let temp = tempfile::tempdir().unwrap();
    let checkout = crate::test_support::repository(temp.path(), "stalled");
    // Opening a FIFO for reading waits for a writer, and reading it then
    // waits for the writer's data, as file access waits on a volume that
    // stopped answering.
    let config = checkout.join(".git/config");
    std::fs::remove_file(&config).unwrap();
    let fifo = std::ffi::CString::new(config.as_os_str().as_bytes()).unwrap();
    // SAFETY: the path is NUL-terminated and outlives the call.
    let made = unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) };
    assert_eq!(made, 0, "mkfifo {}", config.display());

    let source = checkout.to_str().unwrap().to_owned();
    let read = tokio::spawn(async move { identity_in_time(&source).await });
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

#[tokio::test]
async fn digits_select_a_repository_by_its_number_and_never_by_name_or_path() {
    let mut numbered = repository("numbered", "/tmp/numbered", None);
    numbered.number = 2.into();
    let named = repository("named", "/tmp/2", Some("2"));
    let repositories = [named, numbered];
    let selector = Selector::Path {
        value: "2".into(),
        path: "/tmp/2".into(),
    };
    assert_eq!(
        select(&repositories, selector).await.unwrap().id,
        "numbered"
    );
    let unknown = select(&repositories, Selector::from("7"))
        .await
        .unwrap_err();
    assert!(unknown.to_string().contains("number 7"), "{unknown}");
    assert!(NotRegistered::refused(&unknown), "{unknown:#}");
}

#[test]
fn digits_name_nothing_to_register_even_where_a_directory_has_them() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("12");
    std::fs::create_dir(&directory).unwrap();
    let typed = |value: &str| Selector::Path {
        value: value.into(),
        path: directory.clone(),
    };
    assert_eq!(registrable(&typed("12")), None);
    assert_eq!(registrable(&typed("./12")), directory.to_str());
    assert_eq!(
        registrable(&shoal_ids::repository_ids::RepositoryId::from("12").into()),
        None
    );
}
