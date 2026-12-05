use super::super::super::fixtures::repository;
use super::*;

fn registered(id: &str, origin: Option<&str>) -> Registered {
    Registered {
        repository: repository(id),
        origin: origin.map(shoal_protocol::repository::url_key),
    }
}

fn listed(machine: &str, url: &str) -> Listed {
    Listed {
        machine: machine.to_owned(),
        machine_id: machine.into(),
        origin: Some(shoal_protocol::repository::url_key(url)),
        url: Some(url.to_owned()),
        name: url
            .rsplit('/')
            .next()
            .unwrap_or(url)
            .trim_end_matches(".git")
            .to_owned(),
        number: 1.into(),
        shared: false,
    }
}

const APP: &str = "https://forge.test/team/app.git";
const LIB: &str = "https://forge.test/team/lib.git";

/// The hub's repositories: this machine's first, then each origin only
/// other machines have, with the machines that have it.
#[test]
fn a_picker_offers_the_hub_s_repositories() {
    let here = vec![registered("app", Some(APP))];
    let listed = vec![
        listed("desk", APP),
        listed("desk", LIB),
        listed("laptop", LIB),
    ];
    let offered = repository_options(here, listed, None);
    let here: Vec<_> = offered
        .here
        .iter()
        .map(|repository| repository.id.to_string())
        .collect();
    assert_eq!(here, ["app"]);
    let elsewhere: Vec<_> = (offered.elsewhere.iter())
        .map(|option| (option.url.as_str(), option.machines.join(",")))
        .collect();
    assert_eq!(elsewhere, [(LIB, "desk,laptop".to_owned())]);
}

/// `--machine` narrows the picker to that machine's repositories and those
/// shared with every machine.
#[test]
fn a_start_on_a_named_machine_offers_that_machine_s_repositories() {
    let mut shared = registered("shared", None);
    shared.repository.shared_url = Some("https://forge.test/team/shared.git".to_owned());
    let here = vec![
        registered("app", Some(APP)),
        registered("own", Some(LIB)),
        shared,
    ];
    let listed = vec![listed("desk", APP), listed("laptop", LIB)];
    let offered = repository_options(here, listed, Some(&"desk".into()));
    let here: Vec<_> = offered
        .here
        .iter()
        .map(|repository| repository.id.to_string())
        .collect();
    assert_eq!(here, ["app", "shared"]);
    assert!(offered.elsewhere.is_empty(), "{:?}", offered.elsewhere);
}
