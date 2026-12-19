use super::*;
use crate::sessions::HostName;

fn settings(global: &str) -> Effective {
    let config = crate::config::Config::from_toml(global).unwrap();
    config
        .resolve(&crate::config::repo::ConfigLayers::default())
        .unwrap()
}

fn repository_settings(global: &str, repository: &str) -> Effective {
    let config = crate::config::Config::from_toml(global).unwrap();
    config
        .resolve(&crate::config::repo::ConfigLayers {
            worktree_file: crate::config::repo::parse(repository).unwrap(),
            ..Default::default()
        })
        .unwrap()
}

fn origin(host: HostName) -> Origin {
    Origin {
        host,
        group: Some("group".into()),
        place: Some("place".into()),
        data: Default::default(),
        owned: false,
        instance: None,
        nested: None,
    }
}

fn order(settings: &Effective, origin: Option<&Origin>) -> Vec<(HostName, bool)> {
    fallbacks(settings, origin)
        .into_iter()
        .map(|fallback| {
            let joins_origin = matches!(fallback.group, Group::Origin(_));
            (fallback.host.host.name(), joins_origin)
        })
        .collect()
}

#[test]
fn a_start_falls_back_to_its_group_then_the_default_host() {
    use HostName::*;
    for host in [Herdr, Rex] {
        assert_eq!(
            order(&settings(""), Some(&origin(host))),
            [(host, true), (host, false), (Zmx, false)]
        );
    }
    assert_eq!(
        order(&settings("terminal.default_host = 'rex'"), None),
        [(Rex, false)]
    );
    assert_eq!(
        order(
            &settings("terminal.default_host = 'herdr'"),
            Some(&origin(Rex))
        ),
        [(Rex, true), (Rex, false), (Herdr, false)]
    );
}

#[test]
fn hosts_turned_off_go_straight_to_the_default_host() {
    use HostName::*;
    assert_eq!(
        order(
            &settings("[terminal.rex]\nnew_window = false"),
            Some(&origin(Rex))
        ),
        [(Zmx, false)]
    );
    assert_eq!(
        order(
            &settings("[terminal.herdr]\nnew_tab = false"),
            Some(&origin(Herdr))
        ),
        [(Zmx, false)]
    );
    assert_eq!(order(&settings(""), None), [(Zmx, false)]);
}

#[test]
fn a_start_queued_from_a_place_outside_a_group_goes_to_the_default_host() {
    use HostName::*;
    let session = Origin::created(Zmx, "session".into());
    assert_eq!(order(&settings(""), Some(&session)), [(Zmx, false)]);
    assert_eq!(
        order(&settings("terminal.default_host = 'herdr'"), Some(&session)),
        [(Herdr, false)]
    );
}

/// Rex names a block alone, never its session, which Shoal reads from the
/// block.
#[test]
fn a_start_queued_from_a_rex_block_joins_the_session_that_holds_it() {
    use HostName::*;
    let block = Origin::created(Rex, "block".into());
    assert_eq!(
        order(&settings("terminal.default_host = 'herdr'"), Some(&block)),
        [(Rex, true), (Rex, false), (Herdr, false)]
    );
}

#[test]
fn a_default_host_config_turns_off_leaves_queued_starts_no_host() {
    use HostName::*;
    let turned_off = [
        (
            "terminal.default_host = 'rex'",
            "[terminal.rex]\nenabled = false",
        ),
        (
            "terminal.default_host = 'rex'",
            "[terminal.rex]\nnew_window = false",
        ),
        (
            "terminal.default_host = 'herdr'",
            "[terminal.herdr]\nenabled = false",
        ),
        (
            "terminal.default_host = 'herdr'",
            "[terminal.herdr]\nnew_tab = false",
        ),
    ];
    for (global, repository) in turned_off {
        let settings = repository_settings(global, repository);
        assert_eq!(order(&settings, None), [], "{repository}");
        // A background start's preflight refuses what no host would start.
        assert!(first_queued_host(&settings, None).is_none(), "{repository}");
    }
    let settings = repository_settings(
        "terminal.default_host = 'herdr'",
        "[terminal.herdr]\nenabled = false",
    );
    assert_eq!(
        order(&settings, Some(&origin(Rex))),
        [(Rex, true), (Rex, false)]
    );
    for (global, host) in [
        ("", Zmx),
        ("terminal.default_host = 'rex'", Rex),
        ("terminal.default_host = 'herdr'", Herdr),
    ] {
        let settings = repository_settings(global, "");
        let first = first_queued_host(&settings, None).map(|first| first.host.name());
        assert_eq!(first, Some(host));
    }
}

#[tokio::test]
async fn a_foreign_managed_origin_cannot_redirect_a_launch_after_a_default_change() {
    let mut block = origin(HostName::Rex);
    let default = Configured::named(&settings("terminal.default_host = 'rex'"), HostName::Rex);
    let other = Configured::named(&settings(""), HostName::Rex);
    let state = std::path::Path::new("/state");
    let env = crate::env::Environment::default();
    let http = shoal_http::LazyClient::default();
    let id = shoal_ids::space_ids::SpaceId::generate();
    let space = crate::GroupSpace {
        id: &id,
        name: "work",
    };
    block.data.insert("server".into(), "/personal".into());
    assert!(
        default
            .launch_origin(state, &block, space, &env, &http)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        other
            .launch_origin(state, &block, space, &env, &http)
            .await
            .unwrap(),
        Some(block.clone())
    );
    block
        .data
        .insert("server".into(), "/other/rex/control".into());
    for host in [default, other] {
        assert!(
            host.launch_origin(state, &block, space, &env, &http)
                .await
                .unwrap()
                .is_none()
        );
        assert!(host.dedicated_for(Some(&block)).is_some());
    }
}
