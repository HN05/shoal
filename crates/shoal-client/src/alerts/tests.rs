use shoal_protocol::{alerts::Alert, protocol::AlertsFor, space_names::SpaceSelector};

#[test]
fn a_space_listing_marks_its_alerts_on_the_machine_that_answered_it() {
    let shown: Alert = serde_json::from_value(serde_json::json!({
        "id": 1, "seq": 1, "created_at": 0, "kind": "message", "sender": "user",
        "recipient": {"number": 3, "id": "w-shown", "name": "worker"},
        "message": "hi", "read": false, "machine": {"id": "laptop-id", "name": "laptop"},
    }))
    .unwrap();
    let to = AlertsFor::Space {
        space: SpaceSelector::Number(3.into()),
    };
    let listed = super::listed_on(&to, std::slice::from_ref(&shown)).unwrap();
    assert_eq!(
        (
            listed.space.as_str(),
            listed.machine.as_ref().map(|id| id.as_str())
        ),
        ("w-shown", Some("laptop-id"))
    );
    assert_eq!(super::listed_on(&AlertsFor::User, &[shown]), None);
}
