use std::path::Path;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::SpaceRef;

use super::*;

fn below(parent: &str) -> crate::model::Space {
    let mut space = shoal_protocol::test_support::chat("job", None, "chat", Path::new("/job"));
    space.parent = Some(SpaceRef {
        id: SpaceId::from(parent),
        name: "parent".into(),
        worktree: None,
    });
    space
}

#[test]
fn the_machine_s_own_work_runs_no_hooks() {
    assert!(!runs_hooks(&below(SpaceId::SYSTEM)));
    assert!(runs_hooks(&below("chat")));
}
