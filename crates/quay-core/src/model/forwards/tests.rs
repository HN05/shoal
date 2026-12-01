use shoal_protocol::demos::Running;

use crate::{
    Msg,
    effects::{DaemonEffect, Effect, ShellEffect},
    fixtures::{demo, model_with, space, workspace},
    messages::PanelTab,
    model::Model,
    views::panel::{Content, Loadable, PreviewRow},
};

/// A model showing the Preview panel of workspace `w1`, whose listing
/// shows `demos`.
fn previewing(demos: Vec<Running>) -> Model {
    let mut model = model_with(vec![space(workspace("w1", 1, "fix", 0))]);
    model.update(Msg::SelectSpace("w1".into()));
    model.update(Msg::OpenPanel(PanelTab::Preview));
    list(&mut model, demos);
    model
}

/// Answer the Preview panel's read of `w1` with `demos`.
fn list(model: &mut Model, demos: Vec<Running>) -> Vec<Effect> {
    let effects = model.update(Msg::ReloadPanel);
    let Some(Effect::Daemon(DaemonEffect::LoadDemos { load, .. })) = effects.first() else {
        panic!("no read of the demos: {effects:?}");
    };
    model.update(Msg::DemosLoaded {
        space: "w1".into(),
        load: *load,
        result: Ok(demos),
    })
}

fn open(model: &mut Model, name: &str) -> Vec<Effect> {
    model.update(Msg::OpenDemo {
        space: "w1".into(),
        name: name.to_owned(),
    })
}

fn forwarded(model: &mut Model, name: &str, result: Result<&str, &str>) -> Vec<Effect> {
    model.update(Msg::DemoForwarded {
        space: "w1".into(),
        name: name.to_owned(),
        result: result.map(str::to_owned).map_err(str::to_owned),
    })
}

fn row(model: &Model, name: &str) -> PreviewRow {
    let Some(panel) = model.screen().panel else {
        panic!("no panel");
    };
    let Content::Preview(Loadable::Loaded(rows)) = panel.content else {
        panic!("no previews: {:?}", panel.content);
    };
    rows.into_iter().find(|row| row.name == name).unwrap()
}

fn is_forward(effects: &[Effect], name: &str) -> bool {
    matches!(effects, [Effect::Daemon(DaemonEffect::ForwardDemo { name: forwarded, .. })] if forwarded == name)
}

fn is_opening(effects: &[Effect], url: &str) -> bool {
    matches!(effects, [Effect::Shell(ShellEffect::OpenUrl(opened))] if opened == url)
}

#[test]
fn opening_a_demo_elsewhere_forwards_it_once() {
    let mut model = previewing(vec![demo("w1", "site", "web", Some("mini"))]);
    let effects = open(&mut model, "site");
    assert!(is_forward(&effects, "site"), "{effects:?}");
    assert!(open(&mut model, "site").is_empty());
}

#[test]
fn a_forward_shows_its_location_on_the_row_and_opens_it() {
    let mut model = previewing(vec![demo("w1", "site", "web", Some("mini"))]);
    open(&mut model, "site");
    let effects = forwarded(&mut model, "site", Ok("http://localhost:4100"));
    assert!(is_opening(&effects, "http://localhost:4100"), "{effects:?}");
    let shown = row(&model, "site").url;
    assert_eq!(shown.as_deref(), Some("http://localhost:4100"));
    // Opening it again reuses the running forward.
    let effects = open(&mut model, "site");
    assert!(is_opening(&effects, "http://localhost:4100"), "{effects:?}");
}

#[test]
fn a_forwarded_server_demo_shows_its_address_without_opening_it() {
    let mut model = previewing(vec![demo("w1", "api", "server", Some("mini"))]);
    open(&mut model, "api");
    assert!(forwarded(&mut model, "api", Ok("localhost:4100")).is_empty());
    assert_eq!(row(&model, "api").url.as_deref(), Some("localhost:4100"));
}

#[test]
fn a_failed_forward_shows_on_the_row_and_opening_tries_again() {
    let mut model = previewing(vec![demo("w1", "site", "web", Some("mini"))]);
    open(&mut model, "site");
    assert!(forwarded(&mut model, "site", Err("machine mini is offline")).is_empty());
    let failure = row(&model, "site").failure;
    assert_eq!(failure.as_deref(), Some("machine mini is offline"));
    let effects = open(&mut model, "site");
    assert!(is_forward(&effects, "site"), "{effects:?}");
}

#[test]
fn a_listing_without_the_demo_stops_its_forward() {
    let mut model = previewing(vec![demo("w1", "site", "web", Some("mini"))]);
    open(&mut model, "site");
    forwarded(&mut model, "site", Ok("http://localhost:4100"));
    let effects = list(&mut model, Vec::new());
    assert!(
        matches!(&effects[..], [Effect::Daemon(DaemonEffect::StopForward { name, .. })] if name == "site"),
        "{effects:?}"
    );
    // A report of the stopped forward changes nothing.
    assert!(forwarded(&mut model, "site", Err("stopped")).is_empty());
}
