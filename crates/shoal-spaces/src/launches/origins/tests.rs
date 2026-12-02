use super::{Listed, named_elsewhere};

fn listed(name: &str, url: &str) -> Listed {
    Listed {
        machine: "desk".to_owned(),
        machine_id: "desk".into(),
        origin: Some(shoal_protocol::repository::url_key(url)),
        url: Some(url.to_owned()),
        name: name.to_owned(),
        shared: false,
    }
}

#[test]
fn a_start_names_another_machine_s_repository_by_its_name_or_origin() {
    let listed = [listed("app", "https://forge.test/team/app.git")];
    let by_name = named_elsewhere("app", &listed).map(|listed| listed.name.as_str());
    assert_eq!(by_name, Some("app"));
    let by_origin = named_elsewhere("git@forge.test:team/app.git", &listed);
    assert_eq!(by_origin.map(|listed| listed.name.as_str()), Some("app"));
    assert!(named_elsewhere("lib", &listed).is_none());
}
