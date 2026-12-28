use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_protocol::refusal::Reason;
use shoal_protocol::sections::Services;

use super::*;

fn laptop(connected: bool) -> Member {
    Member {
        number: MemberNumber::new(3),
        name: "laptop".into(),
        connected,
        ..Member::unlisted(MemberId::from("8f1c2d3e-machine"))
    }
}

fn listed_on(machine: Member) -> Result<Option<Member>> {
    Ok(Some(machine))
}

fn shown(unreached: &Unreached) -> (Option<Reason>, String) {
    let refusal: anyhow::Error = unreached.refusal("s12".parse().unwrap()).into();
    (Reason::of(&refusal), refusal.to_string())
}

#[test]
fn a_connected_machine_reads_the_space_s_sections() {
    assert_eq!(reached(listed_on(laptop(true))), Ok(Box::new(laptop(true))));
}

#[test]
fn a_machine_the_hub_knows_is_offline_is_named_by_its_selector() {
    let unreached = reached(listed_on(laptop(false))).unwrap_err();
    assert_eq!(
        shown(&unreached),
        (
            Some(Reason::MachineUnreachable),
            "s12 runs on m3, which is offline".to_owned()
        )
    );
}

#[test]
fn a_machine_without_a_number_is_named_by_its_name() {
    let unnumbered = Member {
        number: MemberNumber::default(),
        ..laptop(false)
    };
    let unreached = reached(listed_on(unnumbered)).unwrap_err();
    assert_eq!(
        shown(&unreached).1,
        "s12 runs on machine laptop, which is offline"
    );
}

#[test]
fn a_space_the_hub_lists_nowhere_is_not_called_offline() {
    let unreached = reached(Ok(None)).unwrap_err();
    assert_eq!(
        shown(&unreached),
        (
            Some(Reason::NotFound),
            "s12 is not on this machine, and the hub lists it on no other".to_owned()
        )
    );
}

#[test]
fn a_failed_lookup_says_the_hub_could_not_say_where_the_space_runs() {
    let unreached = reached(Err(anyhow::anyhow!(
        "this machine is not connected to the hub"
    )))
    .unwrap_err();
    let (reason, message) = shown(&unreached);
    assert_eq!(reason, Some(Reason::MachineUnreachable));
    assert_eq!(
        message,
        "the hub could not say where s12 runs: this machine is not connected to the hub"
    );
    assert!(!message.contains("offline"), "{message}");
}

#[test]
fn a_read_of_another_machine_s_section_asks_for_the_same_page() {
    let page = SectionPage {
        limit: Some(5),
        after: Some("40".into()),
        services: Services::Skipped,
        entry: Some("ports".into()),
    };
    let asked = section_read(&SpaceId::from("w1"), Section::Catalog, &page);
    let expected = serde_json::json!({"read_space_section": {
        "space": "w1", "section": "catalog", "entry": "ports", "limit": 5, "after": "40",
        "services": "skipped",
    }});
    assert_eq!(serde_json::to_value(asked).unwrap(), expected);
}
