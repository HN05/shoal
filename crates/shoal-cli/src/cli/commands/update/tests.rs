use super::hub_refusal;

#[test]
fn a_machine_off_the_hub_s_release_hears_that_the_hub_still_refuses_it() {
    let line = hub_refusal(Some("0.39.0"), "0.41.0");
    assert!(line.contains("Shoal 0.39.0"), "{line}");
}

#[test]
fn a_machine_at_the_hub_s_release_or_in_no_hub_hears_nothing_of_it() {
    assert_eq!(hub_refusal(Some("0.39.0"), "0.39.0"), "");
    assert_eq!(hub_refusal(None, "0.41.0"), "");
}
