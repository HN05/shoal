use shoal_protocol::{test_support::pooled_task, time::UnixTime};

use super::stopped_message;

#[test]
fn a_pooled_stop_names_the_resume_that_offers_it_again() {
    let task = pooled_task("pooled", 7, "laptop", (None, 0));
    let listed = task.listed(&"desk".to_owned().into(), UnixTime::from_seconds(0));
    let message = stopped_message(&listed.space);
    assert!(
        message.contains("in the hub's pool") && message.contains("shoal resume s7"),
        "{message}"
    );
}
