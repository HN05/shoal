use super::*;

/// These tests name repositories by URLs and paths that no checkout holds.
struct NoCheckouts;

impl OriginReader for NoCheckouts {
    fn origin<'a>(&'a self, checkout: &'a Path) -> BoxFuture<'a, Result<Option<String>>> {
        panic!("read the origin of {}", checkout.display())
    }
}

fn origins() -> Origins {
    Origins::new(&NoCheckouts)
}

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
        origin: None,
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
            select(&repositories, selector, &origins())
                .await
                .unwrap()
                .id,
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
    let error = select(&repositories, selector, &origins())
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
            select(&repositories, selector, &origins())
                .await
                .unwrap()
                .id,
            "registered"
        );
    }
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
    let key = OriginKey::of("https://example.com/team/Repo.git");
    assert_eq!(key, OriginKey::of("git@EXAMPLE.com:team/Repo.git"));
    assert_eq!(key, OriginKey::of("ssh://git@example.com/team/Repo/"));
    for other in [
        "https://other.com/team/Repo.git",
        "https://example.com/other/Repo.git",
        "https://example.com/team/repo.git",
        "ssh://git@example.com:2222/team/Repo.git",
    ] {
        assert_ne!(key, OriginKey::of(other));
    }
    assert_ne!(
        OriginKey::of("file:///repo.git"),
        OriginKey::of("file:///repo")
    );
}

#[tokio::test]
async fn an_item_url_is_refused_as_no_repository_and_names_its_repository() {
    let repositories = [repository("shoal", "/tmp/shoal", None)];
    let refusal = |value: &'static str| {
        let repositories = &repositories;
        async move { select(repositories, value, &origins()).await.unwrap_err() }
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
    assert_eq!(
        registrable(&"https://example.test/team/other/pulls/3".into()),
        None
    );
    let repository = "https://example.test/team/other";
    assert_eq!(registrable(&repository.into()), Some(repository));
    let nested = "https://gitlab.com/team/subgroup/tree/project.git";
    assert_eq!(registrable(&nested.into()), Some(nested));
    assert_eq!(item(refusal(nested).await), None);
    assert_eq!(item(refusal("missing").await), None);
}

#[tokio::test]
async fn an_id_selects_only_the_repository_with_that_id() {
    let repositories = [
        repository("registered", "/tmp/registered", None),
        repository("other", "/tmp/other", Some("registered-name")),
    ];
    let selected = select(&repositories, Selector::Id("registered".into()), &origins()).await;
    assert_eq!(selected.unwrap().id, "registered");
    for text in ["registered-name", "/tmp/other"] {
        let missing = select(&repositories, Selector::Id(text.into()), &origins()).await;
        let reason = crate::refusal::Reason::of(&missing.unwrap_err());
        assert_eq!(reason, Some(crate::refusal::Reason::NotFound));
    }
}

#[test]
fn another_machine_s_origin_names_the_registration_whose_record_holds_it() {
    let mut moved = repository("moved", "/tmp/moved", None);
    moved.origin = Some("https://example.test/team/renamed.git".into());
    let mut kept = repository("kept", "/tmp/kept", None);
    kept.origin = Some("https://example.test/team/kept".into());
    let unread = repository("unread", "/tmp/unread", None);
    let repositories = [moved, kept, unread];
    let found =
        |url: &str| with_origin(&repositories, &OriginKey::of(url)).map(|repo| repo.id.as_str());
    assert_eq!(found("https://example.test/team/renamed"), Some("moved"));
    assert_eq!(found("https://example.test/team/moved"), None);
    assert_eq!(found("https://example.test/team/kept"), Some("kept"));
    assert_eq!(found("https://example.test/team/unread"), None);
}

#[tokio::test]
async fn a_url_selects_the_registration_whose_source_has_it_before_one_whose_record_does() {
    let mut moved = repository("moved", "/tmp/moved", None);
    moved.origin = Some("https://example.test/team/renamed.git".into());
    let mut clone = repository("clone", "/tmp/clone", None);
    clone.origin = Some("https://example.test/team/moved".into());
    let repositories = [moved, clone];
    let selected = async |url: &str| {
        let selector = Selector::Value(url.to_owned());
        select(&repositories, selector, &origins()).await
    };
    let renamed = selected("https://example.test/team/renamed").await.unwrap();
    assert_eq!(renamed.id.as_str(), "moved");
    let by_source = selected("https://example.test/team/moved").await.unwrap();
    assert_eq!(by_source.id.as_str(), "moved");
    let unknown = selected("https://example.test/team/other")
        .await
        .unwrap_err();
    assert!(NotRegistered::refused(&unknown), "{unknown:#}");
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
        select(&repositories, selector, &origins())
            .await
            .unwrap()
            .id,
        "numbered"
    );
    let unknown = select(&repositories, Selector::from("7"), &origins())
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
