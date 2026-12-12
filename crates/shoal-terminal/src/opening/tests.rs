use super::*;
use crate::sessions::HostName;

fn place(host: HostName, id: &str, nested: Option<Origin>) -> Origin {
    Origin {
        host,
        group: None,
        place: Some(id.into()),
        data: Default::default(),
        owned: false,
        instance: None,
        nested: nested.map(Box::new),
    }
}

fn ids<'a>(places: &[&'a Origin]) -> Vec<(HostName, &'a str)> {
    places
        .iter()
        .map(|place| (place.host, place.id()))
        .collect()
}

#[test]
fn a_rerun_tries_the_session_nested_where_the_agent_stopped_before_the_place() {
    let session = place(HostName::Zmx, "work", None);
    let stopped = place(HostName::Rex, "block:1", Some(session));
    let places = rerun_places(Some(&stopped), &Environment::default());
    assert_eq!(
        ids(&places),
        [(HostName::Zmx, "work"), (HostName::Rex, "block:1")]
    );
}

#[test]
fn a_rerun_never_types_where_the_process_that_starts_it_runs() {
    let stopped = place(HostName::Zmx, "work", None);
    let here = Environment::from_iter([("ZMX_SESSION", "work")]);
    assert_eq!(ids(&rerun_places(Some(&stopped), &here)), []);
    let elsewhere = Environment::from_iter([("ZMX_SESSION", "other")]);
    assert_eq!(
        ids(&rerun_places(Some(&stopped), &elsewhere)),
        [(HostName::Zmx, "work")]
    );
}
