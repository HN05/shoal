use super::*;

#[test]
fn progress_holds_a_ready_launch_and_keeps_its_other_waits() {
    let mut readiness = Readiness::Ready;
    for target in ["i1", "i1", "pr2"] {
        hold(&mut readiness, target.to_owned());
    }
    assert_eq!(
        readiness,
        Readiness::Waiting(vec!["i1".into(), "pr2".into()])
    );
}
