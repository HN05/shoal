use shoal_protocol::{progress::Blocker, protocol::operations::QueuedLaunch};

use super::Preparing;

/// The start of an agent that waits for `blockers`.
fn preparing(blockers: Vec<Blocker>) -> Preparing {
    Preparing {
        issue: None,
        claim: Default::default(),
        pr: None,
        agent: Some(Box::new(QueuedLaunch::new("claude".into()))),
        waiting: None,
        queue_entry: None,
        blockers: blockers.into(),
        unfollowed: false,
        env: None,
    }
}

fn starts_at_once(preparing: &Preparing) -> bool {
    preparing.agent.as_ref().is_some_and(|agent| agent.now)
}

#[test]
fn a_claimed_start_with_nothing_left_to_wait_for_starts_at_once() {
    let mut claimed = preparing(Vec::new());
    claimed.admit_claimed();
    assert!(starts_at_once(&claimed));
}

/// A chat has no preparation to wait for its blockers, and a launch that
/// starts at once cannot wait for any.
#[test]
fn a_claimed_start_its_blockers_hold_again_waits_for_them_in_the_queue() {
    let mut claimed = preparing(vec![Blocker::Space("s4".to_owned())]);
    claimed.admit_claimed();
    assert!(!starts_at_once(&claimed));
}
