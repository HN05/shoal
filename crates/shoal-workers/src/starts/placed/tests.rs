use std::path::Path;

use super::*;
use crate::protocol::ConfigTarget;
use shoal_protocol::test_support;

fn placed(space: Space, new_workspace: bool) -> Placed {
    Placed {
        space: Box::new(space),
        operation: Some("op-1".into()),
        entry: None,
        new_workspace,
    }
}

/// A new workspace, whose checkout may not hold its files yet, is placed
/// under its repository's settings; a reopened one, or a chat, under its
/// own, whether or not it is being prepared.
#[test]
fn a_new_workspace_is_placed_under_its_repositorys_settings() {
    let workspace = test_support::workspace("w1", "repo", "fix", Path::new("/work/fix"));
    let new = placed(test_support::space(&workspace), true).settings_target();
    assert!(
        matches!(&new, ConfigTarget::Repository(repository) if repository.value() == "repo"),
        "{new:?}"
    );
    let reopened = placed(test_support::space(&workspace), false).settings_target();
    assert!(matches!(reopened, ConfigTarget::Space(_)), "{reopened:?}");
    let chat = test_support::chat("c1", Some("repo"), "chat", Path::new("/repo"));
    let chat = placed(chat, true).settings_target();
    assert!(matches!(chat, ConfigTarget::Space(_)), "{chat:?}");
}
