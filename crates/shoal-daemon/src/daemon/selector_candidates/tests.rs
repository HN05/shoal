use std::path::Path;

use serde_json::json;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::model::SpaceLinks;
use shoal_protocol::threads::{Holder, PartyNumber, Sender, ThreadKind};

use super::*;

const ISSUE: &str = "https://git.example.com/o/r/issues/42";
const RUN: &str = "https://git.example.com/o/r/actions/runs/7";
const OTHER: &str = "https://git.example.com/o/other/issues/9";

fn space(id: &str, number: u32, repository: Option<&str>) -> Space {
    let mut space =
        shoal_protocol::test_support::chat(id, repository, "chat", Path::new("/checkout"));
    space.number = SpaceNumber::new(number);
    space.name = format!("{id} work").parse().unwrap();
    space
}

fn linked(kind: &str, url: &str, title: Option<&str>) -> LinkedItem {
    serde_json::from_value(json!({"kind": kind, "url": url, "title": title})).unwrap()
}

fn repository(id: &str, number: u32) -> Repository {
    let mut repository = shoal_protocol::test_support::repository(id, Path::new("/repos/shoal"));
    repository.number = number.into();
    repository
}

fn thread(name: &str, numbers: &[(&str, u32, u32)]) -> Thread {
    let number = |&(space, owner, item): &(&str, u32, u32)| PartyNumber {
        space_id: space.into(),
        number: ItemNumber {
            space: SpaceNumber::new(owner),
            item,
        },
    };
    Thread {
        id: 1,
        number: number(&numbers[0]).number,
        numbers: numbers.iter().map(number).collect(),
        space_id: numbers[0].0.into(),
        space: "work".into(),
        kind: ThreadKind::Question,
        finding: None,
        name: name.into(),
        opener: Sender::Space,
        opener_space: None,
        holder: Holder::User,
        created_at: shoal_protocol::time::UnixTime::from_seconds(1),
        posts: Vec::new(),
        resolution: None,
        settling: None,
        working: false,
        held: false,
        holds: Vec::new(),
        edits: Vec::new(),
    }
}

fn approval(item: u32, status: &str) -> ApprovalRequest {
    serde_json::from_value(json!({
        "number": format!("3.{item}"),
        "space_number": 3,
        "item": item,
        "space_id": "s3",
        "space": "s3 work",
        "target": "secret/token",
        "name": "Read the token",
        "specification": {"tools": ["gh"], "value": "literal"},
        "lifetime": "lease",
        "reason": "Publish",
        "status": status,
        "created_at": 1795900000,
        "decided_at": null,
        "active": true,
    }))
    .unwrap()
}

fn held() -> Held {
    let mut fixing = space("s3", 3, Some("repo"));
    fixing.links = SpaceLinks {
        issues: vec![linked("issue", ISSUE, Some("Fix login"))],
        related: vec![linked("issue", OTHER, None)],
        ..SpaceLinks::default()
    };
    // A space linking only a CI run, with nothing assigned.
    let mut watching = space("s6", 6, Some("repo"));
    watching.links.related = vec![linked("ci", RUN, None)];
    let mut hidden = space("s5", 5, Some("repo"));
    hidden.hidden = true;
    Held {
        spaces: vec![fixing, space("s4", 4, None), hidden, watching],
        repositories: vec![repository("repo", 12), repository("other", 13)],
        origin: Some("https://git.example.com/o/r.git".into()),
        threads: vec![
            thread("Which database?", &[("s3", 3, 2)]),
            thread("Lease race", &[("s4", 4, 1), ("s3", 3, 6)]),
        ],
        approvals: vec![approval(4, "pending"), approval(5, "approved")],
        alerts: Vec::new(),
    }
}

fn asked<'a>(kinds: &'a [Kind], owner: Option<&str>, context: Option<&'a SpaceId>) -> Asked<'a> {
    Asked {
        kinds,
        owner: owner.map(|owner| Selector::parse(owner).unwrap()),
        context,
        repository: None,
    }
}

fn offered(asked: &Asked) -> Vec<(String, String)> {
    let held = held();
    let numbering = numbering(&held.spaces, &held.repositories, asked);
    (candidates(&held, &numbering, asked).into_iter())
        .map(|candidate| (candidate.selector.to_string(), candidate.name))
        .collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    (expected.iter())
        .map(|(selector, name)| (selector.to_string(), name.to_string()))
        .collect()
}

#[test]
fn spaces_and_repositories_complete_by_number_with_their_names() {
    let kinds = [Kind::Space, Kind::Repository];
    assert_eq!(
        offered(&asked(&kinds, None, None)),
        pairs(&[
            ("s3", "s3 work"),
            ("s4", "s4 work"),
            ("s6", "s6 work"),
            ("r12", "shoal"),
            ("r13", "shoal"),
        ])
    );
}

#[test]
fn an_item_alone_is_one_its_context_repository_s_spaces_link_on_its_origin() {
    let context = SpaceId::from("s3");
    let kinds = [Kind::Issue, Kind::Ci];
    assert_eq!(
        offered(&asked(&kinds, None, Some(&context))),
        pairs(&[("i42", "Fix login"), ("ci7", RUN)])
    );
    assert!(offered(&asked(&kinds, None, None)).is_empty());
}

#[test]
fn a_named_repository_numbers_the_items_without_an_owner() {
    let context = SpaceId::from("s3");
    let mut named = asked(&[Kind::Issue], None, Some(&context));
    named.repository = Some("other".into());
    assert!(offered(&named).is_empty());
}

#[test]
fn every_link_completes_where_the_origin_is_unknown() {
    let mut held = held();
    held.origin = None;
    let kinds = [Kind::Issue];
    let asked = asked(&kinds, Some("r12"), None);
    let numbering = numbering(&held.spaces, &held.repositories, &asked);
    let offered: Vec<_> = (candidates(&held, &numbering, &asked).into_iter())
        .map(|candidate| candidate.selector.to_string())
        .collect();
    assert_eq!(offered, ["r12/i9", "r12/i42"]);
}

#[test]
fn a_repository_owner_numbers_its_items_with_its_own_number() {
    let kinds = [Kind::Issue, Kind::Pr];
    assert_eq!(
        offered(&asked(&kinds, Some("r12"), None)),
        pairs(&[("r12/i42", "Fix login")])
    );
    assert!(offered(&asked(&kinds, Some("r13"), None)).is_empty());
}

#[test]
fn a_space_numbers_each_thread_it_takes_part_in_in_its_own_sequence() {
    let kinds = [Kind::Thread];
    assert_eq!(
        offered(&asked(&kinds, Some("s3"), None)),
        pairs(&[("s3/t2", "Which database?"), ("s3/t6", "Lease race")])
    );
    let context = SpaceId::from("s3");
    assert_eq!(
        offered(&asked(&kinds, None, Some(&context))),
        pairs(&[("s3/t2", "Which database?"), ("s3/t6", "Lease race")])
    );
}

#[test]
fn only_a_pending_approval_request_completes() {
    let kinds = [Kind::Approval];
    assert_eq!(
        offered(&asked(&kinds, Some("s3"), None)),
        pairs(&[("s3/ap4", "Read the token")])
    );
}

#[test]
fn an_owner_the_caller_does_not_read_numbers_nothing() {
    let kinds = [Kind::Thread, Kind::Space];
    assert!(offered(&asked(&kinds, Some("s5"), None)).is_empty());
    assert!(offered(&asked(&kinds, Some("s9"), None)).is_empty());
}
