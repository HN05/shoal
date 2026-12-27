use super::*;
use crate::{Entities, Kind, Member, Path};

fn path(text: &str) -> Path {
    let mut paths = Path::parse_all(text).unwrap();
    assert_eq!(paths.len(), 1, "{text}");
    paths.pop().unwrap()
}

fn refused(text: &str) -> String {
    Path::parse_all(text).unwrap_err().to_string()
}

#[test]
fn every_kind_reads_back_from_its_own_section() {
    for kind in LeaseKind::ALL {
        assert_eq!(LeaseKind::of(kind.section()), Some(kind));
    }
    assert_eq!(LeaseKind::of(Section::Leases), None);
}

#[test]
fn a_path_names_a_lease_or_a_value_of_it() {
    let web = || "web".to_owned();
    let kind = LeaseKind::Ports;
    let lease = Member::Lease { kind, name: web() };
    assert_eq!(path("s12/ports/web").member, Some(lease));
    let number = Member::LeaseValue {
        kind,
        name: web(),
        field: LeaseField::Number,
    };
    assert_eq!(path("s12/ports/web/number").member, Some(number));
}

#[test]
fn a_pool_and_a_lease_in_it_are_apart() {
    let named = |name: &str| Member::Lease {
        kind: LeaseKind::Resources,
        name: name.to_owned(),
    };
    assert_eq!(path("s12/resources/devices").member, Some(named("devices")));
    let lease = path("s12/resources/devices/member").member;
    assert_eq!(lease, Some(named("devices/member")));
    let value = path("s12/resources/devices/tests/member").member;
    assert_eq!(
        value,
        Some(Member::LeaseValue {
            kind: LeaseKind::Resources,
            name: "devices/tests".to_owned(),
            field: LeaseField::Member,
        })
    );
}

#[test]
fn a_path_without_a_space_names_a_lease_of_the_one_acted_on() {
    for text in ["ports", "ports/web", "resources/devices/tests", "leases"] {
        assert_eq!(path(text).entities, Entities::Acting, "{text}");
        assert_eq!(path(text).to_string(), text);
        assert_eq!(path(text).kind(), Some(Kind::Space));
    }
    let message = refused("files/notes.md");
    assert!(message.contains("name the entity first"), "{message}");
}

#[test]
fn a_valid_name_round_trips_whatever_it_looks_like() {
    for name in ["pr", "s12", "labels", "history", "a-b_c", "My-Sim", "1"] {
        for prefix in ["", "s12/", "m/", "s:blocked/"] {
            let text = format!("{prefix}sims/{name}");
            assert_eq!(path(&text).to_string(), text);
        }
    }
}

#[test]
fn siblings_name_leases_and_values() {
    let texts = |text: &str| -> Vec<String> {
        let paths = Path::parse_all(text).unwrap();
        paths.iter().map(Path::to_string).collect()
    };
    assert_eq!(
        texts("s12/ports/web,api/number,env"),
        [
            "s12/ports/web/number",
            "s12/ports/web/env",
            "s12/ports/api/number",
            "s12/ports/api/env"
        ]
    );
    assert_eq!(texts("ports,sims"), ["ports", "sims"]);
}

#[test]
fn a_word_that_fits_no_lease_is_refused_with_the_forms_that_do() {
    let message = refused("s12/ports/web/size");
    assert!(message.contains("ports/NAME/number"), "{message}");
    for text in [
        "s12/ports/",
        "s12/ports/we.b",
        "s12/ports/web/number/more",
        "s12/resources//tests",
    ] {
        assert!(Path::parse_all(text).is_err(), "{text}");
    }
    let message = refused("s12/containers/db");
    assert!(message.contains("view `containers` whole"), "{message}");
    let message = refused("pr42/ports/web");
    assert!(message.contains("a PR holds no `ports`"), "{message}");
}

#[test]
fn a_machine_holds_leases_by_name_but_no_one_value() {
    assert_eq!(path("m/ports/web").to_string(), "m/ports/web");
    let message = refused("m1/ports/web/number");
    assert!(message.contains("s12/ports/web"), "{message}");
}
