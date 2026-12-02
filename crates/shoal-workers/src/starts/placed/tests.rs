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

/// A workspace whose worktree does not exist yet, as a new one being
/// prepared, is placed under its repository's settings; one whose worktree
/// exists, as a reopened one, or a chat, under its own.
#[test]
fn a_workspace_without_its_worktree_is_placed_under_its_repositorys_settings() {
    let workspace = test_support::workspace("w1", "repo", "fix", Path::new("/work/fix"));
    let space = placed(test_support::space(&workspace), Some("op-1"));
    let missing = space.settings_target(|_| false);
    assert!(
        matches!(&missing, ConfigTarget::Repository(repository) if repository.value() == "repo"),
        "{missing:?}"
    );
    let reopened = space.settings_target(|_| true);
    assert!(matches!(reopened, ConfigTarget::Space(_)), "{reopened:?}");
    let chat = test_support::chat("c1", Some("repo"), "chat", Path::new("/repo"));
    let chat = placed(chat, None).settings_target(|_| false);
    assert!(matches!(chat, ConfigTarget::Space(_)), "{chat:?}");
}
