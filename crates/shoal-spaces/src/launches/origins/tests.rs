use shoal_protocol::hub::{
    Machine,
    directory::{ListedRepository, RegisteredRepository, RepositoryOrigin},
};

use super::{Listed, named_elsewhere};

fn listed(name: &str, url: &str) -> Listed {
    Listed {
        machine: "desk".to_owned(),
        machine_id: "desk".into(),
        origin: Some(shoal_protocol::repository::OriginKey::of(url)),
        url: Some(url.to_owned()),
        name: name.to_owned(),
        number: 1.into(),
        shared: false,
    }
}

#[test]
fn a_start_names_another_machine_s_repository_by_its_name_or_origin() {
    let listed = [listed("app", "https://forge.test/team/app.git")];
    let by_name = named_elsewhere("app", &listed)
        .unwrap()
        .map(|listed| listed.name.as_str());
    assert_eq!(by_name, Some("app"));
    let by_origin = named_elsewhere("git@forge.test:team/app.git", &listed).unwrap();
    assert_eq!(by_origin.map(|listed| listed.name.as_str()), Some("app"));
    assert!(named_elsewhere("lib", &listed).unwrap().is_none());
}

#[test]
fn a_name_several_origins_carry_names_none_of_them() {
    let listed = [
        listed("app", "https://forge.test/team/app.git"),
        listed("app", "git@forge.test:team/app.git"),
        listed("app", "https://forge.test/other/app.git"),
    ];
    let refused = named_elsewhere("app", &listed).unwrap_err().to_string();
    assert!(refused.contains("other/app.git"), "{refused}");
    let named = named_elsewhere("https://forge.test/other/app.git", &listed).unwrap();
    assert_eq!(
        named.and_then(|listed| listed.url.as_deref()),
        Some("https://forge.test/other/app.git")
    );
}

#[test]
fn digits_name_another_machine_s_repository_by_its_number() {
    let mut lib = listed("lib", "https://forge.test/team/lib.git");
    lib.number = 4.into();
    let listed = [listed("4", "https://forge.test/team/app.git"), lib];
    let named = named_elsewhere("4", &listed).unwrap();
    assert_eq!(named.map(|listed| listed.name.as_str()), Some("lib"));
}

#[test]
fn digits_beyond_every_number_name_no_repository_by_its_name() {
    let listed = [listed("4294967296", "https://forge.test/team/app.git")];
    assert!(named_elsewhere("4294967296", &listed).unwrap().is_none());
}

#[test]
fn another_machine_s_repository_keeps_the_origin_key_it_is_listed_by() {
    let url = "https://forge.test/team/app.git";
    let key = shoal_protocol::repository::OriginKey::of(url);
    let registered = ListedRepository {
        machine: "desk".into(),
        repository: RegisteredRepository {
            id: "r1".into(),
            number: 1.into(),
            repository: RepositoryOrigin {
                origin: Some(key.clone()),
                url: Some(url.to_owned()),
                name: "app".to_owned(),
            },
            shared: false,
        },
    };
    let desk = Machine {
        id: "desk".into(),
        name: "desk".to_owned(),
    };
    let listed = [Listed::of(desk, &registered)];
    assert_eq!(listed[0].origin, Some(key));
    let by_origin = named_elsewhere("git@forge.test:team/app.git", &listed).unwrap();
    assert_eq!(by_origin.map(|listed| listed.name.as_str()), Some("app"));
}
