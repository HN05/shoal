use std::path::Path;

use super::*;
use crate::protocol::ConfigTarget;
use shoal_protocol::test_support;

fn placed(space: Space, operation: Option<&str>) -> Placed {
    Placed {
        space: Box::new(space),
        operation: operation.map(str::to_owned),
        entry: None,
    }
}

/// A workspace still being prepared is placed under its repository's
/// settings, whose worktree may not exist yet; a prepared one, or a chat,
/// under its own.
#[test]
fn a_workspace_being_prepared_is_placed_under_its_repositorys_settings() {
    let workspace = test_support::workspace("w1", "repo", "fix", Path::new("/work/fix"));
    let space = test_support::space(&workspace);
    let preparing = placed(space.clone(), Some("op-1")).settings_target();
    assert!(
        matches!(&preparing, ConfigTarget::Repository(repository) if repository.value() == "repo"),
        "{preparing:?}"
    );
    let prepared = placed(space, None).settings_target();
    assert!(matches!(prepared, ConfigTarget::Space(_)), "{prepared:?}");
    let chat = test_support::chat("c1", Some("repo"), "chat", Path::new("/repo"));
    let chat = placed(chat, Some("op-2")).settings_target();
    assert!(matches!(chat, ConfigTarget::Space(_)), "{chat:?}");
}
