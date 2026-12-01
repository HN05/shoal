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
/// and an existing workspace, a chat in its worktree included, under the
/// workspace's settings; a start into neither leaves them to its launch.
#[test]
fn a_settled_start_names_the_settings_its_mode_or_workspace_decides() {
    let workspace = shoal_protocol::test_support::workspace(
        "w1",
        "repo",
        "topic",
        std::path::Path::new("/tmp/topic"),
    );
    let worker = shape(SpaceKind::Workspace, true);
    let into = settled_target(Some(&worker), Some(&workspace));
    assert!(matches!(into, Some(ConfigTarget::Space(_))), "{into:?}");
    let hosted = settled_target(Some(&shape(SpaceKind::Chat, true)), Some(&workspace));
    assert!(matches!(hosted, Some(ConfigTarget::Space(_))), "{hosted:?}");
    assert!(settled_target(Some(&worker), None).is_none());
    let master = settled_target(Some(&shape(SpaceKind::Chat, false)), None);
    assert!(matches!(master, Some(ConfigTarget::Global)), "{master:?}");
}
