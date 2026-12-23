use serde_json::json;

use super::*;
use crate::output::view::EntityView;
use crate::test_daemon::Connect as _;
use shoal_daemon::test_daemon::TestDaemon;
use shoal_protocol::sections::Overview;

fn asked(paths: &[&str]) -> ViewRequest {
    let paths = paths.iter().flat_map(|text| Path::parse_all(text).unwrap());
    ViewRequest {
        paths: paths.collect(),
        ..ViewRequest::default()
    }
}

/// A daemon with two workspaces and the paths to their worktrees.
async fn two() -> (TestDaemon, Vec<std::path::PathBuf>) {
    let daemon = TestDaemon::start().await;
    let mut worktrees = Vec::new();
    for name in ["first", "second"] {
        worktrees.push(daemon.workspace(name).await.path.clone());
    }
    (daemon, worktrees)
}

fn overview(view: &EntityView) -> Option<&Overview> {
    match &view.details {
        Some(Details::Overview(overview)) => Some(overview),
        _ => None,
    }
}

#[tokio::test]
async fn several_entities_show_a_line_each() {
    let (daemon, _) = two().await;
    let connector = daemon.connector();

    let spaces = read(&connector, &asked(&["s"])).await.unwrap();
    assert_eq!((spaces.views.len(), spaces.total), (2, 2));
    for view in &spaces.views {
        assert!(view.line.is_some() && view.details.is_none());
    }
}

#[tokio::test]
async fn a_set_of_one_shows_what_its_selector_shows() {
    let daemon = TestDaemon::start().await;
    daemon.workspace("only").await;
    let connector = daemon.connector();
    let set = read(&connector, &asked(&["s"])).await.unwrap();
    let only = &set.views[0];
    assert!(overview(only).is_some() && only.line.is_none());
    assert!(only.paths.contains(&"/pr".to_owned()), "{:?}", only.paths);
    let selector = only.selector.unwrap().to_string();
    let named = read(&connector, &asked(&[&selector])).await.unwrap();
    let shown = |views: &Views| {
        let view = overview(&views.views[0]).unwrap();
        let sections = view.sections.iter().map(|held| held.section);
        (views.total, view.line.clone(), sections.collect::<Vec<_>>())
    };
    assert_eq!(shown(&named), shown(&set));
}

#[tokio::test]
async fn an_empty_set_is_a_result_without_views() {
    let daemon = TestDaemon::start().await;
    for paths in [["s"], ["s/progress"]] {
        for layout in [Layout::Fitting, Layout::Summary, Layout::Full] {
            let request = ViewRequest {
                layout,
                ..asked(&paths)
            };
            let views = read(&daemon.connector(), &request).await.unwrap();
            assert_eq!((views.views.len(), views.total), (0, 0));
            assert!(views.next.is_none() && views.partial.is_empty());
        }
    }
}

#[tokio::test]
async fn a_layout_shows_lines_of_one_and_details_of_several() {
    let daemon = TestDaemon::start().await;
    daemon.workspace("first").await;
    let connector = daemon.connector();
    let summary = ViewRequest {
        layout: Layout::Summary,
        ..asked(&["s", "s/leases"])
    };
    let views = read(&connector, &summary).await.unwrap();
    let [space] = views.views.as_slice() else {
        panic!("one space");
    };
    assert!(space.line.is_some() && space.details.is_none());
    assert!(matches!(
        space.sections.as_slice(),
        [SectionView {
            shown: SectionShown::Summary(_),
            ..
        }]
    ));

    daemon.workspace("second").await;
    let full = ViewRequest {
        layout: Layout::Full,
        ..asked(&["s"])
    };
    let views = read(&connector, &full).await.unwrap();
    assert_eq!(views.views.iter().filter_map(overview).count(), 2);
}

#[tokio::test]
async fn a_page_of_one_of_several_shows_its_line_and_the_next() {
    let (daemon, _) = two().await;
    let connector = daemon.connector();
    let page = |after| ViewRequest {
        page: Page {
            limit: Some(1),
            after,
        },
        ..asked(&["s"])
    };
    let first = read(&connector, &page(None)).await.unwrap();
    assert_eq!((first.views.len(), first.total), (1, 2));
    assert!(first.views[0].line.is_some());
    assert_eq!(first.next, first.views[0].selector);

    let second = read(&connector, &page(first.next)).await.unwrap();
    assert_ne!(second.views[0].selector, first.views[0].selector);
    assert!(second.next.is_none());
}

#[tokio::test]
async fn a_section_that_cannot_be_read_keeps_the_others_unless_named_alone() {
    let (daemon, worktrees) = two().await;
    let connector = daemon.connector();
    std::fs::remove_dir_all(&worktrees[0]).unwrap();

    let views = read(&connector, &asked(&["s/diff"])).await.unwrap();
    let failed: Vec<&EntityView> = views.views.iter().filter(|view| view.failed()).collect();
    assert_eq!((views.views.len(), failed.len()), (2, 1));

    let lost = failed[0].selector.unwrap();
    let alone = asked(&[&format!("{lost}/diff")]);
    assert!(read(&connector, &alone).await.is_err());
}

#[tokio::test]
async fn choices_give_each_entity_its_line_whatever_the_paths_name_of_it() {
    let (daemon, _) = two().await;
    let request = ViewRequest {
        layout: Layout::Full,
        ..asked(&["s/progress"])
    };
    let choices = choices(&daemon.connector(), &request).await.unwrap();
    assert_eq!((choices.rows.len(), choices.total), (2, 2));
    assert!(choices.next.is_none());
    for row in &choices.rows {
        assert!(row.line.is_some() && row.sections.is_empty());
    }
}

#[test]
fn joined_pages_hold_each_entity_once_and_name_every_source_that_failed() {
    let page = |spaces: &[u32], partial: &[&str], next: Option<&str>| -> ViewRows {
        let row = |number| {
            let entity = json!({"kind": "space", "id": format!("{number}"), "name": "api"});
            json!({"selector": format!("s{number}"), "entity": entity})
        };
        let rows: Vec<_> = spaces.iter().map(row).collect();
        let page = json!({"rows": rows, "total": 3, "next": next, "partial": partial});
        serde_json::from_value(page).unwrap()
    };
    let first = page(&[3, 2], &["r1 lists only its newest"], Some("s2"));
    let second = page(
        &[2, 1],
        &["r1 lists only its newest", "the hub is offline"],
        None,
    );
    let every = joined(first, second);
    let selectors: Vec<String> = (every.rows.iter())
        .map(|row| row.selector.to_string())
        .collect();
    assert_eq!(selectors, ["s3", "s2", "s1"]);
    assert_eq!((every.total, every.next), (3, None));
    assert_eq!(
        every.partial,
        ["r1 lists only its newest", "the hub is offline"]
    );
}
