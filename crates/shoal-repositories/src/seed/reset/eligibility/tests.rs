use super::*;

#[test]
fn only_untracked_outputs_on_the_same_filesystem_can_move() {
    assert_eq!(
        ineligible("out", false, true),
        Some(Skip::Tracked("out".into()))
    );
    assert_eq!(
        ineligible("out", true, false),
        Some(Skip::Filesystem("out".into()))
    );
    assert_eq!(ineligible("out", true, true), None);
}
