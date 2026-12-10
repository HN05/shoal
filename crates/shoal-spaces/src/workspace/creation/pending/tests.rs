use super::*;

#[test]
fn a_worktree_takes_the_seed_unless_it_copies_a_live_or_outside_worktree() {
    let takes = |source: PendingSource| source.takes_seed();
    let new = PendingSource::New {
        base: None,
        files: None,
    };
    assert!(takes(new));
    let removed_copy = PendingSource::Copy {
        workspace: "source".into(),
        checkpoint: Some(CheckpointNumber::from(3)),
    };
    assert!(
        takes(removed_copy),
        "a checkpoint's files start from the seed"
    );
    let restore = PendingSource::Restore {
        checkpoint: CheckpointNumber::from(3),
        base: None,
    };
    assert!(takes(restore));
    let live_copy = PendingSource::Copy {
        workspace: "source".into(),
        checkpoint: None,
    };
    assert!(!takes(live_copy), "a live copy takes its source's files");
    let outside = PendingSource::Outside {
        path: "/elsewhere".into(),
    };
    assert!(!takes(outside));
}
