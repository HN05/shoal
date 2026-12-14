use quay_core::{
    Model, Msg,
    fixtures::{REPOSITORY, model_with, start_choices},
    views::{Main, thread::DraftView},
};

use super::{after, fields, shown};
use crate::shell::DraftField::{Agent, Branch, Item, Mode, Task};

fn offered(installed: &[&str]) -> Model {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::StartChoicesRead {
        of: quay_core::starts::StartOf::repository(REPOSITORY.into()),
        choices: start_choices(installed, None),
    });
    model
}

fn draft(model: &Model) -> DraftView {
    match model.screen().main {
        Main::Draft(view) => *view,
        main => panic!("expected a draft: {main:?}"),
    }
}

#[test]
fn tab_visits_the_branch_and_each_chooser_with_another_option() {
    let mut unread = model_with(Vec::new());
    unread.update(Msg::NewThread(REPOSITORY.into()));
    assert_eq!(fields(&draft(&unread)), [Task, Branch]);
    assert_eq!(fields(&draft(&offered(&["claude"]))), [Task, Branch, Mode]);
    let both = draft(&offered(&["claude", "codex"]));
    assert_eq!(fields(&both), [Task, Branch, Mode, Agent]);
    assert_eq!(after(&both, Branch), Mode);
    assert_eq!(after(&both, Agent), Task);
}

#[test]
fn tab_visits_the_item_a_draft_starts_on_in_its_branch_s_place() {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThreadOn {
        repository: REPOSITORY.into(),
        item: quay_core::starts::TitledItem {
            item: quay_core::starts::StartItem::Issue(42),
            title: "Login fails".to_owned(),
        },
    });
    assert_eq!(fields(&draft(&model)), [Task, Item]);
    model.update(Msg::DetachItem);
    assert_eq!(shown(&draft(&model), Item), Task);
}

#[test]
fn a_mode_without_a_workspace_takes_the_keys_from_its_branch() {
    let mut model = offered(&["claude", "codex"]);
    model.update(Msg::ChooseMode("plan".into()));
    let planned = draft(&model);
    assert_eq!(fields(&planned), [Task, Mode, Agent]);
    assert_eq!(shown(&planned, Branch), Task);
    assert_eq!(shown(&planned, Agent), Agent);
}
