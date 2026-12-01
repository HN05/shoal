use serde_json::json;
use shoal_protocol::subscriptions::records::Record;

use super::{Content, Loadable, preview_row, size};
use crate::effects::{DaemonEffect, Effect, LoadId};
use crate::{
    Msg,
    fixtures::{chat, demo, model_with, pr, space, workspace},
    messages::PanelTab,
    model::{Forward, Model},
    views::{panel::links::checks, sidebar::PrState},
};

fn content(model: &Model) -> Content {
    model.screen().panel.expect("an open panel").content
}

#[test]
fn a_chat_has_no_diff() {
    let mut model = model_with(vec![space(chat("c1", 1, 0))]);
    model.update(Msg::SelectSpace("c1".into()));
    model.update(Msg::OpenPanel(PanelTab::Diff));
    assert!(matches!(content(&model), Content::Unavailable(_)));
}

/// The read of the selected space's diff that opening its tab starts.
fn read_diff(model: &mut Model) -> LoadId {
    let effects = model.update(Msg::ReloadPanel);
    match &effects[..] {
        [Effect::Daemon(DaemonEffect::LoadDiff { load, .. })] => *load,
        effects => panic!("expected a diff read: {effects:?}"),
    }
}

fn diff_of(model: &mut Model, load: LoadId, result: Result<&str, &str>) {
    model.update(Msg::DiffLoaded {
        space: "w1".into(),
        load,
        result: result.map(str::to_owned).map_err(str::to_owned),
    });
}

#[test]
fn the_diff_tab_shows_what_was_read() {
    let mut model = model_with(vec![space(workspace("w1", 1, "fix", 0))]);
    model.update(Msg::SelectSpace("w1".into()));
    model.update(Msg::OpenPanel(PanelTab::Diff));
    let load = read_diff(&mut model);
    assert!(matches!(content(&model), Content::Diff(Loadable::Loading)));
    diff_of(
        &mut model,
        load,
        Ok("diff --git a/x b/x\n@@ -1 +1 @@\n-a\n+b\n"),
    );
    let Content::Diff(Loadable::Loaded(view)) = content(&model) else {
        panic!("expected a diff");
    };
    assert_eq!(view.summary, "1 file, +1 −1");
    let load = read_diff(&mut model);
    diff_of(&mut model, load, Err("offline"));
    assert!(
        matches!(content(&model), Content::Diff(Loadable::Failed(reason)) if reason == "offline")
    );
}

#[test]
fn an_earlier_read_answering_last_does_not_replace_a_later_one() {
    let mut model = model_with(vec![space(workspace("w1", 1, "fix", 0))]);
    model.update(Msg::SelectSpace("w1".into()));
    model.update(Msg::OpenPanel(PanelTab::Diff));
    let (earlier, later) = (read_diff(&mut model), read_diff(&mut model));
    diff_of(&mut model, later, Ok("diff --git a/new b/new\n"));
    diff_of(&mut model, earlier, Ok("diff --git a/old b/old\n"));
    let Content::Diff(Loadable::Loaded(view)) = content(&model) else {
        panic!("expected a diff");
    };
    assert_eq!(view.files[0].path, "new");
}

#[test]
fn the_pr_tab_counts_each_prs_checks() {
    let checks_json = json!([
        {"name": "build", "state": "success", "complete": true},
        {"name": "test", "state": "failure", "complete": true},
        {"name": "lint", "state": "in_progress", "complete": false},
        {"name": "deploy", "state": "cancelled", "complete": true},
    ]);
    let mut model = model_with(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Link(Box::new(pr("w1", 12, "open", checks_json))),
    ]);
    model.update(Msg::SelectSpace("w1".into()));
    model.update(Msg::OpenPanel(PanelTab::Pr));
    let Content::Pr(cards) = content(&model) else {
        panic!("expected PRs");
    };
    let card = &cards[0];
    assert_eq!((card.number.as_str(), card.state), ("#12", PrState::Open));
    assert_eq!(
        card.checks.summary.as_deref(),
        Some("1 passed, 1 failed, 1 ended otherwise, 1 pending")
    );
    assert_eq!(card.checks.failures, ["test"]);
    assert!(matches!(&card.open.msg, Msg::OpenUrl(url) if url.ends_with("/pulls/12")));
}

#[test]
fn no_checks_give_no_summary() {
    assert_eq!(checks(&[]).summary, None);
}

#[test]
fn sizes_keep_a_whole_number_before_the_point() {
    let cases = [(999, "999 B"), (1_200, "1.2 KB"), (3_400_000, "3.4 MB")];
    for (bytes, text) in cases {
        assert_eq!(size(bytes), text);
    }
}

#[test]
fn a_terminal_demo_is_no_preview() {
    assert!(preview_row(&demo("w1", "shell", "terminal", None), None).is_none());
    let web = preview_row(&demo("w1", "site", "web", None), None).unwrap();
    assert_eq!(
        (web.kind, web.url.as_deref()),
        ("Web page", Some("http://localhost:8080"))
    );
    assert!(matches!(web.open.unwrap().msg, Msg::OpenUrl(_)));
}

#[test]
fn a_demo_elsewhere_opens_through_its_forward() {
    let elsewhere = demo("w1", "site", "web", Some("mini"));
    let unforwarded = preview_row(&elsewhere, None).unwrap();
    assert_eq!(
        (unforwarded.url, unforwarded.machine.as_deref()),
        (None, Some("mini"))
    );
    assert!(matches!(
        unforwarded.open.unwrap().msg,
        Msg::OpenDemo { .. }
    ));
    let running = Forward::Running {
        location: "http://localhost:4100".to_owned(),
    };
    let forwarded = preview_row(&elsewhere, Some(&running)).unwrap();
    assert_eq!(forwarded.url.as_deref(), Some("http://localhost:4100"));
    let failed = Forward::Failed("machine mini is offline".to_owned());
    let failed = preview_row(&elsewhere, Some(&failed)).unwrap();
    assert_eq!(failed.failure.as_deref(), Some("machine mini is offline"));
}

#[test]
fn a_simulator_elsewhere_without_a_viewer_cannot_open() {
    let mut simulator = demo("w1", "app", "simulator", Some("mini"));
    assert!(preview_row(&simulator, None).unwrap().open.is_some());
    simulator.viewer = None;
    assert!(preview_row(&simulator, None).unwrap().open.is_none());
}
