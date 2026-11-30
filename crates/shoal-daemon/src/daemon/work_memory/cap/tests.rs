use super::*;

const CAP: Option<Cap> = Some(Cap {
    high: 1000,
    max: 1050,
});

fn failed() -> anyhow::Result<bool> {
    Err(anyhow::anyhow!("no user bus"))
}

#[test]
fn a_check_logs_each_cap_it_sets() {
    let mut capping = Capping::default();
    let set = capping.observe(CAP, Ok(true)).unwrap();
    assert!(set.contains("capped: throttled above 1000"), "{set}");
    // A slice that keeps the cap logs nothing more.
    assert_eq!(capping.observe(CAP, Ok(false)), None);
    let lifted = capping.observe(None, Ok(true)).unwrap();
    assert!(lifted.contains("lifted"), "{lifted}");
}

#[test]
fn a_check_names_a_cap_it_corrects() {
    let mut capping = Capping::default();
    assert_eq!(capping.observe(CAP, Ok(false)), None);
    // Something else changed the cap the slice had from this daemon.
    let corrected = capping.observe(CAP, Ok(true)).unwrap();
    assert!(corrected.contains("again"), "{corrected}");
}

#[test]
fn a_check_logs_a_failure_once_for_each_cap() {
    let mut capping = Capping::default();
    let failure = capping.observe(CAP, failed()).unwrap();
    assert!(failure.contains("not capped: no user bus"), "{failure}");
    assert_eq!(capping.observe(CAP, failed()), None);
    // Once a check succeeds, the next failure logs again.
    assert!(capping.observe(CAP, Ok(true)).is_some());
    assert!(capping.observe(CAP, failed()).is_some());
}

#[test]
fn a_failure_to_lift_logs_only_a_cap_this_daemon_set() {
    let mut capping = Capping::default();
    assert_eq!(capping.observe(None, failed()), None);
    capping.observe(CAP, Ok(true));
    let failure = capping.observe(None, failed()).unwrap();
    assert!(failure.contains("not lifted"), "{failure}");
}
