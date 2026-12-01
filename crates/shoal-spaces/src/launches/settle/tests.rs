use super::*;
use crate::config::modes::ModeShape;
use crate::model::SpaceKind;

fn shape(kind: SpaceKind, repository: bool) -> ModeShape {
    ModeShape {
        kind,
        repository,
        label: None,
    }
}

/// A mode without a repository places its agent under the global config,
/// a chat in a worktree on this machine under its repository's settings,
/// and another start into an existing workspace under the workspace's; a
/// start into neither leaves them to its launch.
#[test]
fn a_settled_start_names_the_settings_its_mode_or_workspace_decides() {
    let workspace = shoal_protocol::test_support::workspace(
        "w1",
        "repo",
        "topic",
        std::path::Path::new("/tmp/topic"),
    );
    let repository: RepositoryId = "repo".into();
    let worker = shape(SpaceKind::Workspace, true);
    let into = settled_target(Some(&worker), Some(&workspace), None);
    assert!(matches!(into, Some(ConfigTarget::Space(_))), "{into:?}");
    let chat = shape(SpaceKind::Chat, true);
    let hosted = settled_target(Some(&chat), Some(&workspace), Some(&repository));
    assert!(
        matches!(hosted, Some(ConfigTarget::Repository(_))),
        "{hosted:?}"
    );
    let forwarded = settled_target(Some(&chat), Some(&workspace), None);
    assert!(
        matches!(forwarded, Some(ConfigTarget::Space(_))),
        "{forwarded:?}"
    );
    assert!(settled_target(Some(&worker), None, None).is_none());
    let master = settled_target(Some(&shape(SpaceKind::Chat, false)), None, None);
    assert!(matches!(master, Some(ConfigTarget::Global)), "{master:?}");
}
