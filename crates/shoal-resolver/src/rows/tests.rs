use shoal_protocol::entities::Page;
use shoal_selectors::Value;

use super::*;
use crate::stand_in::stand_in;

async fn rows(texts: &[&str]) -> ViewRows {
    rows_as(Caller::root(), texts).await.unwrap()
}

async fn rows_as(caller: &Caller, texts: &[&str]) -> Result<ViewRows> {
    laid_out(caller, Layout::Fitting, texts).await
}

async fn laid_out(caller: &Caller, layout: Layout, texts: &[&str]) -> Result<ViewRows> {
    let mut daemon = stand_in();
    daemon.machines[0].place = crate::daemon::Place::Network {
        number: shoal_ids::member_ids::MemberNumber::new(1),
        reported: crate::daemon::Measured {
            memory_free: Some(1 << 30),
            paused: false,
        },
    };
    rows_of(&daemon, caller, layout, texts).await
}

async fn rows_of(
    daemon: &dyn Daemon,
    caller: &Caller,
    layout: Layout,
    texts: &[&str],
) -> Result<ViewRows> {
    let paths: Vec<Path> = (texts.iter())
        .flat_map(|text| Path::parse_all(text).unwrap())
        .collect();
    let viewing = Viewing {
        paths: &paths,
        layout,
        page: &Page::default(),
    };
    view_rows(daemon, caller, None, viewing).await
}

/// Each row's selector with its fields, as `m1 name=m-one`.
fn shown(rows: &ViewRows) -> Vec<String> {
    let field = |field: &Field| match &field.value {
        Some(Value::Text(text)) => format!("{}={text}", field.property),
        Some(value) => format!("{}={value}", field.property),
        None => format!("{}=-", field.property),
    };
    (rows.rows.iter())
        .map(|row| {
            let fields: Vec<String> = row.fields.iter().map(field).collect();
            format!("{} {}", row.selector, fields.join(" "))
        })
        .collect()
}

#[tokio::test]
async fn the_fields_of_several_paths_join_on_each_entity_they_reach() {
    let rows = rows(&["m/name", "m1/memory/free"]).await;
    assert_eq!(
        shown(&rows),
        ["m2 name=m-two", "m1 name=m-one memory/free=1GiB"]
    );
}

#[tokio::test]
async fn an_entity_reached_by_several_routes_is_one_row() {
    let rows = rows(&["m1/s/name,state", "s3/name"]).await;
    assert_eq!(
        shown(&rows),
        ["s6 name=six state=blocked", "s3 name=three state=working"]
    );
    assert_eq!(rows.total, 2);
}

#[tokio::test]
async fn a_property_an_entity_does_not_record_has_no_value() {
    let rows = rows(&["m2/memory/free", "s3/mode"]).await;
    assert_eq!(shown(&rows), ["s3 mode=-", "m2 memory/free=-"]);
}

#[tokio::test]
async fn paths_that_reach_nothing_answer_with_no_rows() {
    let rows = rows(&["s[priority>100]/name"]).await;
    assert_eq!((rows.rows.len(), rows.total), (0, 0));
}

#[tokio::test]
async fn a_scoped_caller_reads_no_property_of_a_space_it_does_not_read() {
    let caller = Caller::of_space(SpaceId::from("three".to_owned()));
    let refused = rows_as(&caller, &["s4/name"]).await.unwrap_err();
    assert!(
        format!("{refused:#}").contains("s4 is not a space you read"),
        "{refused:#}"
    );
    for texts in [&["m1/s/name"][..], &["s[priority>0]/name"]] {
        let rows = rows_as(&caller, texts).await.unwrap();
        let shown = shown(&rows);
        assert!(shown.contains(&"s3 name=three".to_owned()), "{shown:?}");
        assert!(!shown.iter().any(|row| row.starts_with("s4 ")), "{shown:?}");
    }
}

#[tokio::test]
async fn a_row_joins_the_entity_its_properties_and_its_sections() {
    let rows = rows(&[
        "s3",
        "s3/name",
        "s:working/progress",
        "s:working/files/a,b.txt",
        "s3/progress",
    ])
    .await;
    let of = |row: &&ViewRow| row.selector.to_string() == "s3";
    let row = rows.rows.iter().find(of).unwrap();
    assert!(!row.detailed);
    assert!(matches!(
        &row.line,
        Some(shoal_protocol::status_lines::Line::Space(_))
    ));
    assert_eq!(row.fields.len(), 1);
    let sections: Vec<_> = (row.sections.iter())
        .map(|named| (named.section, named.entry.as_deref()))
        .collect();
    let progress = shoal_selectors::Section::Progress;
    let files = shoal_selectors::Section::Files;
    assert_eq!(sections, [(progress, None), (files, Some("a,b.txt"))]);
}

#[tokio::test]
async fn a_row_of_properties_alone_reads_no_status_line() {
    let rows = rows(&["s3/name"]).await;
    assert!(!rows.rows[0].detailed && rows.rows[0].line.is_none());
}

#[tokio::test]
async fn a_row_reads_its_status_line_only_where_the_layout_shows_it() {
    let (fitting, summary, full) = (Layout::Fitting, Layout::Summary, Layout::Full);
    for (texts, layout, detailed, line) in [
        (&["s3"][..], fitting, true, false),
        (&["s3"], summary, false, true),
        (&["s3", "s3/progress"], fitting, true, false),
        (&["s3", "s6"], fitting, false, true),
        (&["s3", "s6"], full, true, false),
        (&["s3/progress"], fitting, false, false),
        (&["s3/progress"], summary, false, false),
        (&["s3/progress", "s3/log"], fitting, false, true),
        (&["s3/progress", "s6/progress"], full, false, true),
    ] {
        let rows = laid_out(Caller::root(), layout, texts).await.unwrap();
        for row in &rows.rows {
            let shown = (row.detailed, row.line.is_some());
            assert_eq!(shown, (detailed, line), "{texts:?} {layout:?}");
        }
    }
}

#[tokio::test]
async fn a_task_s_space_has_a_row_only_where_a_path_names_it_alone() {
    let task = rows(&["s8"]).await;
    let line = task.rows[0].line.as_ref();
    assert!(matches!(
        line,
        Some(shoal_protocol::status_lines::Line::Task(_))
    ));
    for texts in [&["s8/name"][..], &["s8", "s3"]] {
        assert!(rows_as(Caller::root(), texts).await.is_err(), "{texts:?}");
    }
}

#[tokio::test]
async fn an_offline_hub_makes_only_rows_that_read_records_partial() {
    let mut daemon = stand_in();
    daemon.unreachable = Some("the hub is offline".into());
    for (text, partial) in [
        ("s3/progress", false),
        ("s3", false),
        ("s3/name", true),
        ("s", true),
    ] {
        let rows = rows_of(&daemon, Caller::root(), Layout::Fitting, &[text]).await;
        assert_eq!(!rows.unwrap().partial.is_empty(), partial, "{text}");
    }
}

#[tokio::test]
async fn the_current_machine_is_the_daemon_s_own() {
    let rows = rows(&["m./name"]).await;
    assert_eq!(shown(&rows), ["m1 name=m-one"]);
}

#[tokio::test]
async fn the_machine_alone_shows_what_it_measures_as_m_dot() {
    let mut daemon = stand_in();
    daemon
        .machines
        .retain(|machine| machine.id.as_str() == "m-one");
    daemon.machines[0].place = crate::daemon::Place::Alone;
    daemon.measured = crate::daemon::Measured {
        memory_free: Some(1 << 30),
        paused: false,
    };
    for texts in [["m./name", "m./memory/free"], ["m/name", "m/memory/free"]] {
        let rows = rows_of(&daemon, Caller::root(), Layout::Fitting, &texts);
        let rows = rows.await.unwrap();
        assert_eq!(
            shown(&rows),
            ["m. name=m-one memory/free=1GiB"],
            "{texts:?}"
        );
    }
}

#[tokio::test]
async fn whole_paths_name_the_owner_that_a_reader_leaves_out() {
    let daemon = stand_in();
    let id = daemon.spaces[0].id.clone();
    let paths: Vec<Path> = (["t2/state", "pr:open"].into_iter())
        .flat_map(|text| Path::parse_all(text).unwrap())
        .collect();
    let whole = whole_paths(&daemon, Some(&id), &paths).await.unwrap();
    let texts: Vec<String> = whole.iter().map(ToString::to_string).collect();
    assert_eq!(texts, ["s3/t2/state", "r12/pr:open"]);
}

#[tokio::test]
async fn a_property_whose_read_failed_says_why_beside_the_others() {
    let daemon = crate::stand_in::StandIn {
        checks_error: Some("CI lookup failed: HTTP 500"),
        ..stand_in()
    };
    let texts = ["r12/pr42/title", "r12/pr42/checks", "r12/pr42/conflicted"];
    let rows = rows_of(&daemon, Caller::root(), Layout::Fitting, &texts).await;
    let [row] = <[ViewRow; 1]>::try_from(rows.unwrap().rows).unwrap();
    let read: Vec<Property> = row.fields.iter().map(|field| field.property).collect();
    assert_eq!(read, [Property::Title, Property::Conflicted]);
    let error = row.error.unwrap();
    assert_eq!(error, "checks is unknown: CI lookup failed: HTTP 500");
}
