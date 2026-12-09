use super::{HubRelease, Place, Role, place};

const STATE: i64 = 40;

fn refused_by(version: &str, schema: i64) -> Role {
    Role::Refused(HubRelease {
        version: version.into(),
        schema,
    })
}

fn here(version: Option<&str>, hub_release: Option<&str>) -> Place {
    Place::Here {
        version: version.map(str::to_owned),
        hub_release: hub_release.map(str::to_owned),
    }
}

#[test]
fn a_machine_on_its_own_installs_what_it_asks_for_here() {
    let asked = Some("0.40.2".to_owned());
    let placed = place(Role::OnItsOwn, asked, STATE).unwrap();
    assert_eq!(placed, here(Some("0.40.2"), None));
}

#[test]
fn the_hub_rolls_out_what_it_asks_for() {
    let asked = Some("0.40.2".to_owned());
    let placed = place(Role::Hub, asked.clone(), STATE).unwrap();
    assert_eq!(placed, Place::RollOut(asked));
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
    let placed = place(refused_by("0.39.0", STATE), None, STATE).unwrap();
    assert_eq!(placed, here(Some("0.39.0"), Some("0.39.0")));
}

#[test]
fn a_refused_machine_installs_another_release_it_asks_for_here() {
    let asked = Some("0.41.0".to_owned());
    let placed = place(refused_by("0.39.0", STATE), asked, STATE).unwrap();
    assert_eq!(placed, here(Some("0.41.0"), Some("0.39.0")));
}

#[test]
fn a_refused_machine_never_installs_a_hub_release_too_old_for_its_state() {
    let refused = place(refused_by("0.39.0", STATE - 1), None, STATE).unwrap_err();
    let refused = refused.to_string();
    assert!(refused.contains("cannot read the state"), "{refused}");
}
