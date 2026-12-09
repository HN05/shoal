use shoal_protocol::hub::HubUpdate;

use super::{hub_refusal, hub_update_message};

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

#[test]
fn a_hub_at_the_release_asked_for_is_up_to_date() {
    let updated = HubUpdate {
        running: "1.3.0".into(),
        rollout: None,
        restarts: true,
    };

    let message = hub_update_message(&updated);

    assert!(message.contains("1.3.0 is up to date"), "{message}");
}
