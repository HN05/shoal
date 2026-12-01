use super::*;
use crate::config::modes::ModeShape;
use crate::model::SpaceKind;
use shoal_protocol::launches::SpaceChoice;

fn shape(kind: SpaceKind, repository: bool) -> ModeShape {
    ModeShape {
        kind,
        repository,
        label: None,
    }
}

fn in_workspace() -> Launch {
    Launch {
        in_workspace: Some(SpaceChoice::Space("3".parse().unwrap())),
        ..Launch::default()
    }
}

/// The settings of a start are those of the existing workspace it goes
/// into, else its repository's; a chat in a workspace's worktree takes its
/// repository's, and a mode without a repository the global config.
#[test]
fn a_settled_start_runs_under_the_settings_of_where_it_goes() {
    let repository: RepositoryId = "repo".into();
    let workspace = shoal_protocol::test_support::workspace(
        "w1",
        "repo",
        "topic",
        std::path::Path::new("/tmp/topic"),
    );
    let worker = shape(SpaceKind::Workspace, true);
    let target = |launch: &Launch, mode: &ModeShape, workspace| {
        settled_target(launch, Some(mode), workspace, Some(repository.clone()))
    };
    let into = target(&in_workspace(), &worker, Some(&workspace));
    assert!(matches!(into, ConfigTarget::Space(_)), "{into:?}");
    let chat = shape(SpaceKind::Chat, true);
    let hosted = target(&in_workspace(), &chat, Some(&workspace));
    assert!(matches!(hosted, ConfigTarget::Repository(_)), "{hosted:?}");
    let new = target(&Launch::default(), &worker, None);
    assert!(matches!(new, ConfigTarget::Repository(_)), "{new:?}");
    let master = target(&Launch::default(), &shape(SpaceKind::Chat, false), None);
    assert!(matches!(master, ConfigTarget::Global), "{master:?}");
}

#[test]
fn before_its_mode_a_start_runs_under_the_workspace_or_repository_it_names() {
    let repository: RepositoryId = "repo".into();
    let named = early_target(&in_workspace(), Some(&repository));
    assert!(matches!(named, ConfigTarget::Space(_)), "{named:?}");
    let found = early_target(&Launch::default(), Some(&repository));
    assert!(matches!(found, ConfigTarget::Repository(_)), "{found:?}");
    let none = early_target(&Launch::default(), None);
    assert!(matches!(none, ConfigTarget::Global), "{none:?}");
}
