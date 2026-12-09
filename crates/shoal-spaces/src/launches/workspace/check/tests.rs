use super::*;

#[test]
fn a_blocked_start_leaves_its_base_to_its_worktree_s_creation() {
    let base = Some("origin/later".to_owned());
    let unblocked = Launch {
        base: base.clone(),
        ..Launch::default()
    };
    assert!(checks_base_now(&unblocked));
    let blocked = Launch {
        base,
        blockers: vec!["7".into()],
        ..Launch::default()
    };
    assert!(!checks_base_now(&blocked));
}
