use super::*;
use shoal_protocol::launches::placing::Attach;

fn settings() -> Effective {
    crate::config::Config::from_toml("")
        .unwrap()
        .resolve(&Default::default())
        .unwrap()
}

fn entered(terminal: &Terminal, starts_in_its_terminal: bool) -> Placing {
    let launch = Launch::default();
    let workspace = SpaceSelector::parse("1").unwrap();
    let created = Created {
        workspace: &workspace,
        reused: false,
        launch: &launch,
        terminal,
    };
    entering_placing(&settings(), &created, starts_in_its_terminal).unwrap()
}

#[test]
fn the_users_terminal_enters_its_new_workspace_here() {
    let terminal = Terminal {
        here: true,
        attended: true,
        ..Terminal::default()
    };
    assert_eq!(entered(&terminal, true).attach, Some(Attach::Here));
}

#[test]
fn a_space_process_leaves_its_new_workspace_to_the_daemon() {
    assert_eq!(entered(&Terminal::default(), false).attach, None);
}

#[test]
fn a_new_workspace_is_placed_by_its_repository_and_a_reopened_one_by_its_own() {
    let workspace = shoal_protocol::test_support::workspace(
        "w1",
        "r1",
        "fix",
        std::path::Path::new("/work/fix"),
    );
    assert!(matches!(
        settings_target(&workspace, false),
        ConfigTarget::Repository(_)
    ));
    assert!(matches!(
        settings_target(&workspace, true),
        ConfigTarget::Space(SpaceSelector::Id(id)) if id == workspace.id
    ));
}
