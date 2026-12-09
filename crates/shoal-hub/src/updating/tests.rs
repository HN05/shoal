use super::{HubRelease, Place, Role, place};

const STATE: i64 = 40;

fn refused_by(version: &str, schema: i64) -> Role {
    Role::Refused(HubRelease {
        version: version.into(),
        schema,
    })
}

#[test]
fn a_machine_on_its_own_installs_what_it_asks_for_here() {
    let asked = Some("0.40.2".to_owned());
    let placed = place(Role::OnItsOwn, asked.clone(), STATE).unwrap();
    assert_eq!(placed, Place::Here(asked));
}

#[test]
fn a_joined_machine_has_the_hub_install_what_it_asks_for() {
    assert_eq!(place(Role::Joined, None, STATE).unwrap(), Place::Hub(None));
    let asked = Some("0.39.0".to_owned());
    let placed = place(Role::Joined, asked.clone(), STATE).unwrap();
    assert_eq!(placed, Place::Hub(asked));
}

#[test]
fn a_refused_machine_installs_the_hub_s_release_here() {
    let hub = Some("0.39.0".to_owned());
    let placed = place(refused_by("0.39.0", STATE), None, STATE).unwrap();
    assert_eq!(placed, Place::Here(hub.clone()));
    let placed = place(refused_by("0.39.0", STATE), hub.clone(), STATE).unwrap();
    assert_eq!(placed, Place::Here(hub));
}

#[test]
fn a_refused_machine_refuses_another_release_than_the_hub_s() {
    let asked = Some("0.41.0".to_owned());
    let refused = place(refused_by("0.39.0", STATE), asked, STATE).unwrap_err();
    let refused = refused.to_string();
    assert!(refused.contains("--version 0.41.0 on the hub"), "{refused}");
}

#[test]
fn a_refused_machine_never_installs_a_release_too_old_for_its_state() {
    let refused = place(refused_by("0.39.0", STATE - 1), None, STATE).unwrap_err();
    let refused = refused.to_string();
    assert!(refused.contains("cannot read the state"), "{refused}");
}
