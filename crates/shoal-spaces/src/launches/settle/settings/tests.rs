use super::super::fixtures::modes;
use super::*;
use crate::config::modes::ModeName;

#[test]
fn a_chat_mode_in_an_existing_workspace_hosts_a_chat_there() {
    let in_workspace = |mode: ModeName| Launch {
        in_workspace: Some(shoal_protocol::launches::SpaceChoice::Space(
            "3".parse().unwrap(),
        )),
        mode: Some(mode),
        ..Launch::default()
    };
    assert!(hosts_chat(&in_workspace(ModeName::PLAN), &modes()));
    assert!(!hosts_chat(&in_workspace(ModeName::DEFAULT), &modes()));
    let new = Launch {
        mode: Some(ModeName::PLAN),
        ..Launch::default()
    };
    assert!(!hosts_chat(&new, &modes()));
}

/// A start runs under the global config in a mode without a repository,
/// under its repository's as a chat in a worktree, and under the
/// workspace's it goes into; otherwise its branch decides.
#[test]
fn a_start_runs_under_the_settings_its_mode_and_workspace_decide() {
    let repository: RepositoryId = "repo".into();
    let workspace: SpaceSelector = "3".parse().unwrap();
    let decided = |without, hosted, workspace: Option<&SpaceSelector>| {
        start_target(without, hosted, workspace.cloned(), Some(&repository))
    };
    let global = decided(true, true, Some(&workspace));
    assert!(
        matches!(global, StartTarget::Settled(ConfigTarget::Global)),
        "{global:?}"
    );
    let hosted = decided(false, true, Some(&workspace));
    assert!(
        matches!(hosted, StartTarget::Settled(ConfigTarget::Repository(_))),
        "{hosted:?}"
    );
    let into = decided(false, false, Some(&workspace));
    assert!(
        matches!(into, StartTarget::Settled(ConfigTarget::Space(_))),
        "{into:?}"
    );
    let branch = decided(false, false, None);
    assert!(matches!(branch, StartTarget::OfBranch), "{branch:?}");
}
