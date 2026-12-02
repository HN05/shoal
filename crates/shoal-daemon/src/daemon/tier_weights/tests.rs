use super::*;

fn failed() -> anyhow::Result<bool> {
    Err(anyhow::anyhow!("no user bus"))
}

#[test]
fn a_check_logs_the_weights_it_sets_and_those_it_corrects() {
    let mut weighing = Weighing::default();
    let set = weighing.observe(Ok(true)).unwrap();
    assert!(!set.contains("again"), "{set}");
    // Slices that keep their weights log nothing more.
    assert_eq!(weighing.observe(Ok(false)), None);
    let corrected = weighing.observe(Ok(true)).unwrap();
    assert!(corrected.contains("again"), "{corrected}");
}

#[test]
fn a_check_logs_a_failure_once_until_one_succeeds() {
    let mut weighing = Weighing::default();
    let failure = weighing.observe(failed()).unwrap();
    assert!(failure.contains("no user bus"), "{failure}");
    assert_eq!(weighing.observe(failed()), None);
    assert_eq!(weighing.observe(Ok(false)), None);
    assert!(weighing.observe(failed()).is_some());
}
