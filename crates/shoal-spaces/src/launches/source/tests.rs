use shoal_protocol::launches::{Carried, Launch, LaunchSource};

use super::start_source;

fn carrying(source: Option<LaunchSource>) -> Launch {
    Launch {
        forwarded: Some(Carried {
            source,
            ..Carried::default()
        }),
        ..Launch::default()
    }
}

fn nightly() -> LaunchSource {
    LaunchSource::Trigger {
        name: "nightly".into(),
        firing: "nightly-firing".into(),
    }
}

#[test]
fn a_start_another_machine_sent_keeps_the_source_it_carries() {
    let source = start_source(&carrying(Some(nightly())), true).unwrap();
    assert_eq!(source, nightly());
}

/// A client's start that another machine passed on as the client sent it,
/// such as one in an existing workspace there, carries no source.
#[test]
fn a_start_without_a_carried_source_is_manual() {
    for (launch, from_elsewhere) in [
        (Launch::default(), false),
        (Launch::default(), true),
        (carrying(None), true),
    ] {
        let source = start_source(&launch, from_elsewhere).unwrap();
        assert_eq!(source, LaunchSource::Manual, "{launch:?}");
    }
}

#[test]
fn a_client_names_no_source_of_its_own() {
    for source in [nightly(), LaunchSource::Manual] {
        assert!(start_source(&carrying(Some(source)), false).is_err());
    }
}
