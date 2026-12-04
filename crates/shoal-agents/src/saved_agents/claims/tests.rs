use super::*;

fn this() -> Identity {
    shoal_core::process::identity::capture(std::process::id())
        .unwrap()
        .expect("the test's own process")
}

/// A process that ran and ended.
fn ended() -> Identity {
    let mut child = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    let identity = shoal_core::process::identity::capture(child.id())
        .unwrap()
        .expect("the running child");
    child.kill().unwrap();
    child.wait().unwrap();
    identity
}

#[test]
fn only_the_claims_of_ended_claimants_are_abandoned() {
    let claimants = Claimants::default();
    claimants.hold(vec![ClaimId::for_test(1), ClaimId::for_test(2)], ended());
    claimants.hold(vec![ClaimId::for_test(3)], this());

    let mut abandoned = claimants.abandoned();
    abandoned.sort();
    assert_eq!(abandoned, [ClaimId::for_test(1), ClaimId::for_test(2)]);
    // Each is released once.
    assert!(claimants.abandoned().is_empty());
}
