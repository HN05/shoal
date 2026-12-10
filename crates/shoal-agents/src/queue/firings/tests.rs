use super::*;

#[test]
fn only_a_trigger_s_source_of_that_firing_names_it() {
    let firing = FiringId::from("nightly-firing");
    let trigger = |firing: &str| StoredSource::Trigger {
        name: "nightly".into(),
        firing: firing.into(),
    };
    assert!(from_firing(Some(&trigger("nightly-firing")), &firing));
    assert!(!from_firing(Some(&trigger("other")), &firing));
    assert!(!from_firing(Some(&StoredSource::Manual), &firing));
    assert!(!from_firing(None, &firing));
}
