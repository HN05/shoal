use std::path::Path;

use serde_json::json;
use shoal_protocol::{hub::directory::HubView, list_status::ListStatus, test_support};

use super::*;

const ISSUE: &str = "https://forge.example/team/app/issues/7";
const PR: &str = "https://forge.example/team/app/pulls/7";
const OTHER_ISSUE: &str = "https://forge.example/team/lib/issues/7";

/// This machine's space `id`, numbered `number`, that links each URL of
/// `links` under its relation.
fn space(id: &str, number: u32, links: &[(&str, &str)]) -> Space {
    let mut space = test_support::chat(id, Some("repo"), "chat", Path::new("/repo"));
    space.number = shoal_ids::space_ids::SpaceNumber::new(number);
    let item = |url: &str| {
        let kind = if url.contains("/pulls/") {
            "pr"
        } else {
            "issue"
        };
        json!({"kind": kind, "url": url})
    };
    let under = |relation: &str| -> Vec<_> {
        (links.iter())
            .filter(|(linked, _)| *linked == relation)
            .map(|(_, url)| item(url))
            .collect()
    };
    let assigned = under("assigned");
    let (issues, prs): (Vec<_>, Vec<_>) =
        (assigned.into_iter()).partition(|item| item["kind"] == "issue");
    space.links = serde_json::from_value(json!({
        "issues": issues, "prs": prs,
        "opened": under("opened"), "related": under("related"),
    }))
    .unwrap();
    space
}

/// A space another machine lists: its ID, its number and its items, each a
/// role and a URL.
type Listing<'a> = (&'a str, u32, &'a [(&'a str, &'a str)]);

/// The other machine `desktop`'s spaces.
fn elsewhere(spaces: &[Listing<'_>]) -> HubView {
    let spaces: Vec<_> = (spaces.iter())
        .map(|(id, number, items)| {
            let items: Vec<_> = (items.iter())
                .map(|(role, url)| json!({"url": url, "role": role}))
                .collect();
            json!({
                "machine": "desktop",
                "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
                "id": id,
                "number": number,
                "name": id,
                "status": "waiting",
                "items": items,
            })
        })
        .collect();
    serde_json::from_value(json!({
        "machine": "laptop",
        "machines": [{
            "id": "desktop", "number": 2, "kind": "machine", "name": "Desktop",
            "version": null, "joined_at": 0, "last_seen": null, "connected": true, "hub": false,
        }],
        "spaces": spaces,
    }))
    .unwrap()
}

/// `spaces` on this machine, `Laptop`, with no agent queued.
fn laptop(spaces: &[Space]) -> Here<'_> {
    Here {
        spaces,
        machine: "Laptop",
        queued: &[],
    }
}

fn wanted(kind: LinkKind, input: &str) -> (LinkKind, ItemInput) {
    (kind, input.parse().unwrap())
}

/// The IDs and relations of the spaces the lookup finds here and in `view`.
fn found_ids(
    (kind, input): &(LinkKind, ItemInput),
    here: &[Space],
    view: Option<&HubView>,
) -> Result<Vec<(String, Option<ItemRole>)>> {
    let wanted = Wanted::of(*kind, input)?;
    let mut owners = owners_here(&wanted, &laptop(here));
    owners.extend(view.map_or_else(Vec::new, |view| owners_elsewhere(&wanted, view)));
    let spaces = found(&wanted, owners)?;
    Ok((spaces.into_iter())
        .map(|space| (space.id.to_string(), space.relation))
        .collect())
}

#[test]
fn the_assigned_and_opening_spaces_are_found_the_assigned_first_and_a_related_one_never() {
    let here = [
        space("plan", 1, &[("opened", ISSUE)]),
        space("worker", 2, &[("assigned", ISSUE)]),
        space("coordinator", 3, &[("related", ISSUE)]),
    ];
    let found = found_ids(&wanted(LinkKind::Issue, "7"), &here, None).unwrap();
    assert_eq!(
        found,
        [
            ("worker".to_owned(), Some(ItemRole::Assigned)),
            ("plan".to_owned(), Some(ItemRole::Opened)),
        ]
    );
}

#[test]
fn a_done_space_is_still_found() {
    let mut done = space("worker", 2, &[("assigned", PR)]);
    test_support::finish(&mut done);
    let found = found_ids(&wanted(LinkKind::Pr, "7"), &[done], None).unwrap();
    assert_eq!(found, [("worker".to_owned(), Some(ItemRole::Assigned))]);
}

#[test]
fn an_item_of_another_kind_with_the_number_finds_nothing() {
    let here = [space("worker", 2, &[("assigned", PR)])];
    let error = found_ids(&wanted(LinkKind::Issue, "7"), &here, None).unwrap_err();
    let error = format!("{error:#}");
    assert!(
        error.contains("no space is assigned or opened i7"),
        "{error}"
    );
}

#[test]
fn another_machines_spaces_join_this_machines_with_their_machine_and_state() {
    let here = [space("plan", 1, &[("opened", PR)])];
    let view = elsewhere(&[
        ("remote-worker", 52, &[("assigned", PR)]),
        ("remote-other", 53, &[("assigned", ISSUE)]),
    ]);
    let (kind, input) = wanted(LinkKind::Pr, PR);
    let wanted = Wanted::of(kind, &input).unwrap();
    let mut owners = owners_here(&wanted, &laptop(&here));
    owners.extend(owners_elsewhere(&wanted, &view));
    let found = found(&wanted, owners).unwrap();
    let lines: Vec<_> = (found.iter())
        .map(|space| {
            let relation = space.relation.map(ItemRole::as_str);
            (
                space.number.get(),
                space.machine.as_str(),
                space.state,
                relation,
            )
        })
        .collect();
    assert_eq!(
        lines,
        [
            (52, "Desktop", ListStatus::Waiting, Some("assigned")),
            (1, "Laptop", ListStatus::of(&here[0]), Some("opened")),
        ]
    );
}

#[test]
fn a_number_linked_in_several_repositories_needs_its_url() {
    let here = [space("app", 1, &[("assigned", ISSUE)])];
    let view = elsewhere(&[("lib", 2, &[("assigned", OTHER_ISSUE)])]);
    let error = found_ids(&wanted(LinkKind::Issue, "7"), &here, Some(&view)).unwrap_err();
    let error = format!("{error:#}");
    assert!(error.contains("pass its URL"), "{error}");
    let found = found_ids(&wanted(LinkKind::Issue, OTHER_ISSUE), &here, Some(&view)).unwrap();
    assert_eq!(found, [("lib".to_owned(), Some(ItemRole::Assigned))]);
}

#[test]
fn a_url_of_another_kind_is_refused() {
    let (kind, input) = wanted(LinkKind::Issue, PR);
    assert!(Wanted::of(kind, &input).is_err());
}

#[test]
fn only_issues_and_prs_are_listed_elsewhere() {
    for (kind, listed) in [
        (LinkKind::Issue, true),
        (LinkKind::Pr, true),
        (LinkKind::Ci, false),
    ] {
        let (kind, input) = wanted(kind, "7");
        assert_eq!(Wanted::of(kind, &input).unwrap().listed_elsewhere(), listed);
    }
}

#[test]
fn a_space_that_owns_the_number_in_two_repositories_needs_its_url() {
    let here = [space(
        "both",
        1,
        &[("assigned", ISSUE), ("opened", OTHER_ISSUE)],
    )];
    let error = found_ids(&wanted(LinkKind::Issue, "7"), &here, None).unwrap_err();
    let error = format!("{error:#}");
    assert!(error.contains("pass its URL"), "{error}");
    let found = found_ids(&wanted(LinkKind::Issue, OTHER_ISSUE), &here, None).unwrap();
    assert_eq!(found, [("both".to_owned(), Some(ItemRole::Opened))]);
}

mod properties;

#[test]
fn a_start_that_waits_in_the_hub_s_pool_is_found_as_its_issue_s_owner() {
    let mut view = elsewhere(&[]);
    let pooled = json!({
        "machine": "desktop", "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0, "id": "pooled", "number": 7,
        "name": "pooled", "kind": "chat", "status": "queued", "pooled": true,
        "items": [{"url": ISSUE, "role": "assigned"}],
    });
    view.directory
        .pooled
        .push(serde_json::from_value(pooled).unwrap());
    let found = found_ids(&wanted(LinkKind::Issue, ISSUE), &[], Some(&view)).unwrap();
    assert_eq!(found, [("pooled".to_owned(), Some(ItemRole::Assigned))]);
}
