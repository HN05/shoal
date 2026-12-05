use std::path::Path;

use super::*;
use crate::env::Environment;
use crate::model::SpaceRef;
use shoal_protocol::test_support;

/// The chat `lead`, with the workspace `child` below it, reading `child`
/// and the workspace `outside`, which is not below it.
fn spaces() -> Spaces {
    let workspace =
        |id: &str| test_support::space(&test_support::workspace(id, "repo", id, Path::new("/w")));
    let mut lead = test_support::chat("lead", Some("repo"), "chat", Path::new("/repo"));
    let (mut child, outside) = (workspace("child"), workspace("outside"));
    let read = |space: &Space| {
        serde_json::from_value(serde_json::json!({
            "id": space.id, "number": 2, "name": space.name, "path": "/w",
        }))
        .unwrap()
    };
    lead.reads = vec![read(&child), read(&outside)];
    lead.children = vec![child.space_ref()];
    child.parent = Some(SpaceRef {
        id: lead.id.clone(),
        name: lead.name.clone(),
        worktree: None,
    });
    Spaces(vec![lead, child, outside])
}

fn ids(spaces: Vec<Space>) -> Vec<String> {
    spaces
        .into_iter()
        .map(|space| space.id.to_string())
        .collect()
}

#[test]
fn a_scoped_process_acts_on_a_read_space_only_while_it_is_below_its_own() {
    let env = Environment::from_iter([(shoal_protocol::env::SPACE, "lead")]);
    assert_eq!(
        ids(Scoping::Scoped.reached_below(spaces(), &env)),
        ["child"]
    );
    let all = ids(Scoping::Unscoped.reached_below(spaces(), &env));
    assert_eq!(all, ["lead", "child", "outside"]);
}
