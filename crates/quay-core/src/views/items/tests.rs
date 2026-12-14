use shoal_protocol::model::Relation;
use shoal_protocol::subscriptions::records::{LinkingSpace, QueuedLaunch};

use super::*;
use crate::{
    fixtures::{NOW, REPOSITORY, model_with, named, open_item, open_items, space, workspace},
    views::Main,
};

fn shown(model: &mut Model) -> ItemsView {
    model.update(Msg::ShowItems(REPOSITORY.parse().unwrap()));
    match model.screen().main {
        Main::Items(view) => *view,
        _ => panic!("the main view shows no open items"),
    }
}

#[test]
fn issues_and_prs_list_apart_newest_first() {
    let mut model = model_with(Vec::new());
    model.update(open_items(
        vec![
            open_item("issue", 3, "Old bug"),
            open_item("pr", 9, "Fix"),
            open_item("issue", 7, "New bug"),
        ],
        Some(NOW - 300),
        None,
    ));

    let view = shown(&mut model);

    let numbers = |rows: &[ItemRow]| {
        rows.iter()
            .map(|row| row.number.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(numbers(&view.issues), ["#7", "#3"]);
    assert_eq!(numbers(&view.prs), ["#9"]);
    assert_eq!(view.read, "Read 5m ago");
    assert_eq!(view.error, None);
}

#[test]
fn a_list_not_read_yet_says_why_its_read_failed() {
    let mut model = model_with(Vec::new());
    model.update(open_items(
        Vec::new(),
        None,
        Some("no user_token for forge.example"),
    ));

    let view = shown(&mut model);

    assert_eq!(view.read, "Not read yet");
    assert_eq!(
        view.error.as_deref(),
        Some("no user_token for forge.example")
    );
}

#[test]
fn an_item_shows_what_shoal_does_about_it() {
    let work = named(workspace("w1", 1, "fix", 0), "Fix the login");
    let mut model = model_with(vec![space(work.clone())]);
    let mut item = open_item("issue", 7, "Login fails");
    item.spaces.push(LinkingSpace {
        space_id: work.space.id.clone(),
        relation: Relation::Assigned,
    });
    item.queued.push(QueuedLaunch {
        entry: "q1".parse().unwrap(),
        blockers: vec!["#3".into()],
        held_by: Some(shoal_protocol::model::HeldBy::Disk),
    });
    item.blocks.push(work.space.id.clone());
    model.update(open_items(vec![item], Some(NOW), None));

    let view = shown(&mut model);

    let row = &view.issues[0];
    assert_eq!(
        row.shoal,
        [
            "Worked in Fix the login",
            "Queued, waiting for #3, held for disk space",
            "Blocks Fix the login"
        ]
    );
    let labels: Vec<_> = row
        .actions
        .iter()
        .map(|action| action.label.as_str())
        .collect();
    assert_eq!(labels, ["Open", "Go to Fix the login"]);
    assert!(row.start.is_none(), "a thread works it already");
}

#[test]
fn an_item_no_thread_works_offers_a_thread_that_starts_on_it() {
    let opener = workspace("w1", 1, "fix", 0);
    let mut model = model_with(vec![space(opener.clone())]);
    let mut pr = open_item("pr", 9, "Fix the login");
    pr.spaces.push(LinkingSpace {
        space_id: opener.space.id.clone(),
        relation: Relation::Opened,
    });
    model.update(open_items(
        vec![open_item("issue", 7, "Login fails"), pr],
        Some(NOW),
        None,
    ));

    let view = shown(&mut model);

    let starts = |row: &ItemRow| match row.start.as_ref().map(|start| &start.msg) {
        Some(Msg::NewThreadOn { item, .. }) => Some(item.clone()),
        _ => None,
    };
    let on = |item, title: &str| {
        Some(TitledItem {
            item,
            title: title.to_owned(),
        })
    };
    assert_eq!(
        starts(&view.issues[0]),
        on(StartItem::Issue(7), "Login fails")
    );
    assert_eq!(
        starts(&view.prs[0]),
        on(StartItem::Pr(9), "Fix the login"),
        "a thread that only opened it works it no more"
    );
}

#[test]
fn a_list_no_longer_shown_is_stale() {
    let mut model = model_with(Vec::new());
    model.update(open_items(
        vec![open_item("issue", 7, "Bug")],
        Some(NOW),
        None,
    ));
    shown(&mut model);
    model.update(Msg::NewThread(REPOSITORY.parse().unwrap()));

    let view = shown(&mut model);

    assert!(
        view.stale.is_some(),
        "a list it stopped following shows as stale"
    );
    assert_eq!(view.issues.len(), 1);
}

#[test]
fn a_list_whose_subscription_fails_says_why_before_any_read() {
    let mut model = model_with(Vec::new());
    shown(&mut model);
    model.update(Msg::SourceLost {
        source: crate::replica::Source::open_items(&REPOSITORY.parse().unwrap()),
        reason: "the daemon is busy".into(),
    });

    let view = shown(&mut model);

    let stale = view.stale.unwrap_or_default();
    assert!(stale.ends_with(": the daemon is busy"), "{stale}");
    model.update(open_items(Vec::new(), Some(NOW), None));
    assert_eq!(shown(&mut model).stale, None);
}
