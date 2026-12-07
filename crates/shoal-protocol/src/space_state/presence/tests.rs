use super::*;

#[test]
fn a_chat_is_ready() {
    assert_eq!(Presence::of(&SpaceSnapshot::chat()), Presence::Ready);
}

#[test]
fn a_workspace_follows_its_worktree() {
    let preparing = SpaceSnapshot::workspace(WorkspaceState::Preparing);
    assert_eq!(Presence::of(&preparing), Presence::Preparing);
    let removing = SpaceSnapshot::workspace(WorkspaceState::Removing);
    assert_eq!(Presence::of(&removing), Presence::Removing);
}

#[test]
fn a_move_outranks_what_the_worktree_does() {
    let snapshot = SpaceSnapshot {
        moving: Some(MovePhase::Delivering),
        ..SpaceSnapshot::workspace(WorkspaceState::Stopping)
    };
    assert_eq!(
        Presence::of(&snapshot),
        Presence::Moving {
            phase: MovePhase::Delivering
        }
    );
}

#[test]
fn a_move_carries_a_chat() {
    let snapshot = SpaceSnapshot {
        moving: Some(MovePhase::Packing),
        ..SpaceSnapshot::chat()
    };
    assert_eq!(
        Presence::of(&snapshot),
        Presence::Moving {
            phase: MovePhase::Packing
        }
    );
}

#[test]
fn a_space_moved_away_once_its_destination_has_it() {
    let moving = |phase| Presence::Moving { phase };
    // The move may still fail and leave the space here.
    assert!(!moving(MovePhase::Delivering).moved_away());
    assert!(!moving(MovePhase::Settling).moved_away());
    assert!(moving(MovePhase::Delivered).moved_away());
}
