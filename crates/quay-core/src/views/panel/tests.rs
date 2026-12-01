use serde_json::json;
use shoal_protocol::{demos::Running, subscriptions::records::Record};

use super::{Content, Loadable, preview_row, size};
use crate::effects::{DaemonEffect, Effect, LoadId};
use crate::{
    Msg,
    fixtures::{chat, model_with, pr, space, workspace},
    messages::PanelTab,
    model::Model,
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
    let demo = |kind: &str, url: Option<&str>| -> Running {
        serde_json::from_value(json!({
            "workspace_id": "w1", "workspace": "fix", "execution_id": "e1", "started_at": 0,
            "has_run": true, "kind": kind, "url": url, "id": "l1", "name": "site", "host": "zmx",
        }))
        .unwrap()
    };
    assert!(preview_row(&demo("terminal", None)).is_none());
    let web = preview_row(&demo("web", Some("http://localhost:8080"))).unwrap();
    assert_eq!(
        (web.kind, web.url.as_deref()),
        ("Web page", Some("http://localhost:8080"))
    );
    assert!(web.open.is_some());
    let mut elsewhere = demo("web", Some("http://localhost:8080"));
    elsewhere.machine = Some(serde_json::from_value(json!({"id": "m2", "name": "mini"})).unwrap());
    let remote = preview_row(&elsewhere).unwrap();
    assert_eq!(
        (remote.url, remote.machine.as_deref()),
        (None, Some("mini"))
    );
    assert!(remote.open.is_none());
}
