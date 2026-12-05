use super::*;

fn key(origin: &str) -> Option<String> {
    Some(origin.to_owned())
}

fn entry(
    here: Option<&'static str>,
    elsewhere: &[&'static str],
) -> Grouped<&'static str, &'static str> {
    Grouped {
        here,
        elsewhere: elsewhere.to_vec(),
    }
}

#[test]
fn another_machine_s_registration_joins_this_machine_s_of_its_origin() {
    let here = [("app", key("forge/app")), ("lib", key("forge/lib"))];
    let elsewhere = [
        ("desk:lib", key("forge/lib")),
        ("laptop:lib", key("forge/lib")),
    ];
    assert_eq!(
        by_origin(here, elsewhere),
        [
            entry(Some("app"), &[]),
            entry(Some("lib"), &["desk:lib", "laptop:lib"]),
        ]
    );
}

#[test]
fn an_origin_only_other_machines_register_follows_this_machine_s_as_one_entry() {
    let here = [("app", key("forge/app"))];
    let elsewhere = [
        ("desk:tool", key("forge/tool")),
        ("desk:app", key("forge/app")),
        ("laptop:tool", key("forge/tool")),
    ];
    assert_eq!(
        by_origin(here, elsewhere),
        [
            entry(Some("app"), &["desk:app"]),
            entry(None, &["desk:tool", "laptop:tool"]),
        ]
    );
}

#[test]
fn a_repository_without_an_origin_is_an_entry_of_its_own() {
    let here = [("scratch", None::<String>)];
    let elsewhere = [("desk:scratch", None), ("laptop:scratch", None)];
    assert_eq!(
        by_origin(here, elsewhere),
        [
            entry(Some("scratch"), &[]),
            entry(None, &["desk:scratch"]),
            entry(None, &["laptop:scratch"]),
        ]
    );
}
