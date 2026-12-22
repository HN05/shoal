use shoal_forge_types::items::link::LinkKind;
use shoal_protocol::space_names::SpaceName;

use super::*;

const ISSUE: &str = "https://forge.example/team/repo/issues/7";

fn issue() -> ItemRef {
    ItemRef::parse_kind(LinkKind::Issue, ISSUE).unwrap()
}

fn party(name: &str, coordinator: &str) -> Party {
    Party {
        worker: Worker {
            id: SpaceId::from(name),
            number: None,
            name: SpaceName::from(name.to_owned()),
            machine: None,
            prs: Vec::new(),
        },
        coordinator: Receiver::Here(SpaceId::from(coordinator)),
    }
}

fn recipients(notices: &[Notice]) -> Vec<String> {
    (notices.iter())
        .map(|notice| match notice {
            Notice::Space(id, _) => format!("space {id}"),
            Notice::Coordinator(about, _) => {
                format!("coordinator of {}", about.id.as_ref().unwrap())
            }
        })
        .collect()
}

#[test]
fn a_shared_coordinator_hears_of_the_pair_once() {
    let (claimer, other) = (party("second", "lead"), party("first", "lead"));
    let notices = pair_notices(&issue(), &claimer, &other, "took it on with --yes");
    assert_eq!(
        recipients(&notices),
        ["space second", "space first", "coordinator of second"]
    );
}

#[test]
fn each_of_two_coordinators_hears_of_the_pair() {
    let (claimer, other) = (party("second", "lead"), party("first", "0"));
    let notices = pair_notices(&issue(), &claimer, &other, "took it on with --yes");
    assert_eq!(
        recipients(&notices),
        [
            "space second",
            "space first",
            "coordinator of second",
            "coordinator of first",
        ]
    );
}

#[test]
fn each_side_hears_of_the_other_and_the_cause() {
    let (claimer, other) = (party("second", "0"), party("first", "0"));
    let cause = Sharing::Carried { prs: Vec::new() }.cause();
    let notices = pair_notices(&issue(), &claimer, &other, cause);
    let [
        Notice::Space(_, mine),
        Notice::Space(_, theirs),
        Notice::Coordinator(_, pair),
    ] = &notices[..]
    else {
        panic!("{notices:?}");
    };
    assert!(
        mine.contains("\"first\"") && mine.contains("restore"),
        "{mine}"
    );
    assert!(
        theirs.contains("\"second\"") && theirs.contains(ISSUE),
        "{theirs}"
    );
    assert!(
        pair.contains("\"first\"") && pair.contains("\"second\""),
        "{pair}"
    );
}
