use serde_json::{Value, json};
use shoal_daemon::test_daemon::TestDaemon;
use shoal_protocol::entities::Entity;
use shoal_protocol::protocol::{ErrorCode, RemoteError, SpaceChange};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{Path, Selector};

use super::*;
use crate::connection::Connector;
use crate::output::view::EntityView;
use crate::test_daemon::Connect as _;

fn asked(paths: &[&str]) -> ViewRequest {
    let paths = paths.iter().flat_map(|text| Path::parse_all(text).unwrap());
    ViewRequest {
        paths: paths.collect(),
        ..ViewRequest::default()
    }
}

async fn follow(daemon: &TestDaemon, paths: &[&str]) -> (LiveView<Connector>, Views) {
    let (live, first) = (LiveView::open(daemon.connector(), asked(paths)).await).unwrap();
    let LiveChange::Snapshot(views) = first else {
        panic!("a live view starts with a snapshot");
    };
    (live, views)
}

/// What `live` shows once `settled` holds of it, starting with `views`.
async fn until(
    live: &mut LiveView<Connector>,
    views: &mut Views,
    settled: impl Fn(&[EntityView]) -> bool,
) {
    while !settled(&views.views) {
        for change in live.next().await.unwrap() {
            views.apply(change);
        }
    }
}

fn names(views: &[EntityView]) -> Vec<&str> {
    (views.iter())
        .filter_map(|view| match &view.entity {
            Entity::Space { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_set_gains_changes_and_loses_members_across_a_restart() {
    let mut daemon = TestDaemon::start().await;
    let first = daemon.workspace("first").await;
    let (mut live, mut views) = follow(&daemon, &["s/name"]).await;
    assert_eq!(names(&views.views), ["first"]);

    daemon.workspace("second").await;
    until(&mut live, &mut views, |views| views.len() == 2).await;

    let change = SpaceChange {
        name: Some("renamed".parse().unwrap()),
        ..SpaceChange::default()
    };
    let rename = crate::spaces::set_space(SpaceSelector::id(&first.id), change);
    rename.send(&daemon.connector()).await.unwrap();
    until(&mut live, &mut views, |views| {
        names(views).contains(&"renamed")
    })
    .await;
    assert_eq!(views.total, 2);

    daemon.restart().await;
    crate::removal::remove(
        &daemon.connector(),
        SpaceSelector::id(&first.id),
        shoal_core::removal::UnsavedWork::All,
    )
    .await
    .unwrap();
    until(&mut live, &mut views, |views| views.len() == 1).await;
    assert_eq!(names(&views.views), ["second"]);
}

#[tokio::test]
async fn an_entity_named_by_its_selector_ends_the_view_once_it_is_gone() {
    let daemon = TestDaemon::start().await;
    let space = daemon.workspace("only").await;
    let selector = Selector::Space(space.number).to_string();
    let (mut live, _) = follow(&daemon, &[&selector]).await;
    crate::removal::remove(
        &daemon.connector(),
        SpaceSelector::id(&space.id),
        shoal_core::removal::UnsavedWork::All,
    )
    .await
    .unwrap();
    let ended = loop {
        if let Err(ended) = live.next().await {
            break ended;
        }
    };
    assert!(crate::connection::not_found(&ended), "{ended:#}");
}

#[test]
fn a_space_shown_with_its_details_shows_the_prs_its_line_does() {
    let paths = Path::parse_all("s3").unwrap();
    let pace = |prs: Value, detailed: bool| {
        let line = json!({
            "kind": "space", "name": "api", "worktree": true, "status": "working", "prs": prs,
        });
        let mut view = json!({"entity": {"kind": "space", "id": "three", "name": "api"}});
        match detailed {
            true => {
                let line = json!({"selector": "s3", "line": line});
                view["details"] = json!({"overview": {"line": line}});
            }
            false => view["line"] = line,
        }
        let view: EntityView = serde_json::from_value(view).unwrap();
        Pace::of(&paths, [shown(&view)])
    };
    let prs = || json!([{"selector": "pr7", "state": {}}]);
    assert_eq!(pace(prs(), true), pace(prs(), false));
    assert_ne!(pace(prs(), true), pace(json!([]), true));
}

#[test]
fn only_a_read_that_a_later_one_may_do_without_keeps_the_view() {
    let refused = |code| {
        let message = "refused".to_owned();
        anyhow::Error::from(RemoteError { code, message })
    };
    assert!(passes(&anyhow::anyhow!("the forge answered 502")));
    assert!(passes(&refused(ErrorCode::MachineUnreachable)));
    assert!(!passes(&refused(ErrorCode::NotFound)));
    assert!(!passes(&refused(ErrorCode::ScopeDenied)));
    let closed = std::io::Error::from(std::io::ErrorKind::UnexpectedEof);
    assert!(!passes(&closed.into()));
}
