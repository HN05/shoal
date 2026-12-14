use serde_json::json;
use shoal_protocol::{
    model::SpaceRef,
    space_state::{SpaceSnapshot, SpaceState},
    state::WorkspaceState,
    subscriptions::records::{ActivityState, Record, SpaceRecord},
    test_support::states,
};

use super::{PrState, Sidebar, ThreadRow};
use crate::{
    Msg,
    fixtures::{
        NOW, REPOSITORY, chat, model_with, named, pr, repository, space, with_agent, workspace,
    },
    messages::ProjectKey,
    settings::Change,
};

fn below(mut record: SpaceRecord, parent: &SpaceRecord) -> SpaceRecord {
    record.space.parent = Some(SpaceRef {
        id: parent.space.id.clone(),
        name: parent.space.name.clone(),
        worktree: None,
    });
    record
}

fn rows(sidebar: &Sidebar) -> Vec<(String, usize)> {
    (sidebar.projects.iter())
        .flat_map(|project| &project.threads)
        .map(|row: &ThreadRow| (row.title.clone(), row.depth))
        .collect()
}

fn titles(sidebar: &Sidebar) -> Vec<String> {
    rows(sidebar).into_iter().map(|(title, _)| title).collect()
}

#[test]
fn projects_come_by_their_latest_use() {
    let mut other = workspace("w2", 2, "b", 0);
    other.space.repository = Some(shoal_protocol::model::SpaceRepository::without_worktree(
        "r2".into(),
    ));
    let model = model_with(vec![
        Record::Repository(repository("r2", "older", 0)),
        space(workspace("w1", 1, "a", 0)),
        space(other),
    ]);
    let names: Vec<_> = (model.screen().sidebar.projects.iter())
        .map(|project| project.name.clone())
        .collect();
    assert_eq!(names, ["shoal", "older"]);
}

#[test]
fn threads_come_by_latest_activity_each_followed_by_the_spaces_below_it() {
    let old = named(workspace("w1", 1, "a", 100), "Old");
    let new = named(workspace("w2", 2, "b", 200), "New");
    let child = named(below(workspace("w3", 3, "c", 50), &old), "Child");
    let active = with_agent(
        named(workspace("w4", 4, "d", 10), "Active"),
        ActivityState::Working,
        300,
    );
    let model = model_with(vec![space(old), space(new), space(child), space(active)]);
    assert_eq!(
        rows(&model.screen().sidebar),
        [
            ("Active".to_owned(), 0),
            ("New".to_owned(), 0),
            ("Old".to_owned(), 0),
            ("Child".to_owned(), 1),
        ]
    );
}

#[test]
fn a_filter_finds_threads_by_branch_and_lists_them_flat() {
    let parent = named(workspace("w1", 1, "login-fix", 100), "Parent");
    let child = named(
        below(workspace("w2", 2, "login-tests", 50), &parent),
        "Child",
    );
    let other = named(workspace("w3", 3, "docs", 0), "Other");
    let mut model = model_with(vec![space(parent), space(child), space(other)]);
    model.update(Msg::FilterSidebar("LOGIN".to_owned()));
    assert_eq!(
        rows(&model.screen().sidebar),
        [("Parent".to_owned(), 0), ("Child".to_owned(), 0)]
    );
}

#[test]
fn settings_hide_done_threads_but_never_the_selected_one() {
    let mut done = named(workspace("w1", 1, "a", 0), "Done");
    let finished = states::done(SpaceSnapshot::workspace(WorkspaceState::Ready));
    done.space.space_state = SpaceState::of(&finished);
    let talk = named(chat("c1", 2, 10), "Talk");
    let mut model = model_with(vec![space(done.clone()), space(talk.clone())]);
    assert_eq!(titles(&model.screen().sidebar), ["Talk"]);
    model.update(Msg::SelectSpace(done.space.id.clone()));
    assert_eq!(titles(&model.screen().sidebar), ["Talk", "Done"]);
    model.update(Msg::SelectSpace(talk.space.id.clone()));
    model.update(Msg::ChangeSetting(Change::ShowDone(true)));
    assert_eq!(titles(&model.screen().sidebar), ["Talk", "Done"]);
}

#[test]
fn a_collapsed_project_lists_no_threads() {
    let mut model = model_with(vec![space(workspace("w1", 1, "a", 0))]);
    model.update(Msg::ToggleProject(ProjectKey::Repository(
        REPOSITORY.into(),
    )));
    let sidebar = model.screen().sidebar;
    assert!(!sidebar.projects[0].expanded);
    assert!(sidebar.projects[0].threads.is_empty());
}

#[test]
fn a_pending_start_shows_first_in_its_project() {
    let mut model = model_with(vec![space(named(workspace("w1", 1, "a", NOW), "Existing"))]);
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::EditComposer(
        "Look into the cache\nand more".to_owned(),
    ));
    model.update(Msg::SubmitComposer);
    let sidebar = model.screen().sidebar;
    let first = &sidebar.projects[0].threads[0];
    assert_eq!(first.title, "Look into the cache");
    assert!(first.pending && first.selected && first.space.is_none());
    assert_eq!(titles(&sidebar).len(), 2);
}

#[test]
fn a_pending_start_on_an_item_without_a_task_shows_by_the_item_s_title() {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThreadOn {
        repository: REPOSITORY.into(),
        item: crate::starts::TitledItem {
            item: crate::starts::StartItem::Issue(42),
            title: "Login fails".to_owned(),
        },
    });
    model.update(Msg::SubmitComposer);
    let sidebar = model.screen().sidebar;
    assert_eq!(sidebar.projects[0].threads[0].title, "Login fails");
}

#[test]
fn a_pending_rename_shows_its_new_name() {
    let record = workspace("w1", 1, "a", 0);
    let mut model = model_with(vec![space(record.clone())]);
    model.update(Msg::Rename {
        space: record.space.id.clone(),
        name: "Renamed".to_owned(),
    });
    let sidebar = model.screen().sidebar;
    let row = &sidebar.projects[0].threads[0];
    assert_eq!((row.title.as_str(), row.pending), ("Renamed", true));
}

#[test]
fn a_row_shows_the_newest_pr_and_how_many_more() {
    let model = model_with(vec![
        space(workspace("w1", 1, "a", 0)),
        Record::Link(Box::new(pr("w1", 12, "merged", json!([])))),
        Record::Link(Box::new(pr("w1", 15, "open", json!([])))),
    ]);
    let sidebar = model.screen().sidebar;
    let badge = sidebar.projects[0].threads[0].pr.clone().unwrap();
    assert_eq!(
        (badge.text.as_str(), badge.state),
        ("#15 +1", PrState::Open)
    );
}

#[test]
fn a_lost_source_marks_its_rows_stale() {
    let mut model = model_with(vec![space(workspace("w1", 1, "a", 0))]);
    model.update(Msg::Tick(crate::fixtures::at(NOW + 120)));
    model.update(Msg::SourceLost {
        source: crate::replica::Source::local(),
        reason: "stopped".to_owned(),
    });
    let sidebar = model.screen().sidebar;
    assert_eq!(
        sidebar.projects[0].threads[0].stale.as_deref(),
        Some("Unreachable; last current 2m ago")
    );
}
