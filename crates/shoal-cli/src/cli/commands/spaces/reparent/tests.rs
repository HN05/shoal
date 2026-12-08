use super::moved_line;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{Reparented, SpaceRef};

fn named(name: &str) -> SpaceRef {
    SpaceRef {
        id: SpaceId::from(name),
        name: name.into(),
        worktree: None,
    }
}

#[test]
fn a_move_names_the_old_and_the_new_place() {
    let moved = Reparented {
        space: named("child"),
        from: Some(named("lead")),
        to: None,
        changed: true,
    };

    let line = moved_line(&moved);

    assert!(line.contains("from below lead to the top level"), "{line}");
}

#[test]
fn a_space_already_in_place_says_so() {
    let stayed = Reparented {
        space: named("child"),
        from: Some(named("lead")),
        to: Some(named("lead")),
        changed: false,
    };

    let line = moved_line(&stayed);

    assert!(line.contains("child is below lead already"), "{line}");
}
