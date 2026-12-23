use serde_json::json;

use super::*;

fn desks() -> RepositoryElsewhere {
    serde_json::from_value(json!({
        "machine": "desk", "machine_id": "m-desk", "id": "r-desk", "number": 1, "name": "web",
        "origin": "forge/web",
    }))
    .unwrap()
}

#[test]
fn a_picked_registration_acts_on_its_machine_alone_unless_others_are_named() {
    let found = picked(&[], desks(), Machines::Found);
    assert_eq!(found.named, "r-desk");
    assert!(found.local.is_none());
    assert!(
        matches!(found.machines, Machines::Named(named) if named == [MachineSelector::Named("m-desk".into())])
    );
    let all = picked(&[], desks(), Machines::All);
    assert!(matches!(all.machines, Machines::All));
}

#[test]
fn a_picked_registration_names_the_one_here_whose_recorded_origin_it_shares() {
    let path = std::path::Path::new("/tmp/web");
    let mut here = shoal_protocol::test_support::repository("r-here", path);
    here.source = "https://forge/old-web".into();
    here.origin = Some("https://forge/web.git".into());
    let mut desks = desks();
    desks.registered.repository.origin = here.origin_key();
    let found = picked(std::slice::from_ref(&here), desks.clone(), Machines::Found);
    assert_eq!(found.local.map(|local| &local.id), Some(&here.id));
    here.origin = None;
    let found = picked(std::slice::from_ref(&here), desks, Machines::Found);
    assert!(found.local.is_none());
}
