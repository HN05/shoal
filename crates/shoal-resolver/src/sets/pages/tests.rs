use shoal_protocol::entities::Entity;

use super::*;

fn candidates(texts: &[&str]) -> Vec<Candidate> {
    (texts.iter())
        .map(|text| Candidate {
            shared: None,
            queue_position: None,
            selector: text.parse().unwrap(),
            entity: Entity::Alert { number: 0 },
            holds: Vec::new(),
        })
        .collect()
}

fn selectors(found: &[Candidate]) -> Vec<String> {
    found
        .iter()
        .map(|found| found.selector.to_string())
        .collect()
}

#[test]
fn members_come_by_kind_then_owner_then_newest_first_each_once() {
    let found = candidates(&["r12/pr3", "s2", "r12/pr9", "s7", "r3/pr4", "s2", "m1"]);
    let (shown, total, next) = paged(found, &Page::default());
    assert_eq!(
        selectors(&shown),
        ["s7", "s2", "m1", "r3/pr4", "r12/pr9", "r12/pr3"]
    );
    assert_eq!((total, next), (6, None));
}

#[test]
fn a_page_after_a_member_no_longer_there_starts_where_it_was() {
    let page = Page {
        limit: Some(1),
        after: Some("s5".parse().unwrap()),
    };
    let (shown, total, next) = paged(candidates(&["s7", "s4", "s2"]), &page);
    assert_eq!(selectors(&shown), ["s4"]);
    assert_eq!(
        (total, next.map(|next| next.to_string())),
        (3, Some("s4".into()))
    );
}

#[test]
fn pages_of_one_reach_members_whose_owners_share_a_number() {
    let found = [
        "s4/t2/post1",
        "s3/t2/post1",
        "r1/pr42/review1",
        "r2/pr42/review1",
    ];
    let mut seen = Vec::new();
    let mut after = None;
    loop {
        let page = Page {
            limit: Some(1),
            after,
        };
        let (shown, _, next) = paged(candidates(&found), &page);
        seen.extend(selectors(&shown));
        match next {
            Some(next) => after = Some(next),
            None => break,
        }
        assert!(seen.len() <= found.len(), "{seen:?}");
    }
    seen.sort();
    let mut expected = found.map(String::from).to_vec();
    expected.sort();
    assert_eq!(seen, expected);
}

#[test]
fn queued_prs_come_in_queue_order_across_pages() {
    let mut found = candidates(&["r12/pr3", "r12/pr9", "r12/pr5"]);
    for (candidate, position) in found.iter_mut().zip([0, 2, 1]) {
        candidate.queue_position = Some(position);
    }
    let first = Page {
        limit: Some(2),
        after: None,
    };
    let (shown, _, next) = paged(found.clone(), &first);
    assert_eq!(selectors(&shown), ["r12/pr3", "r12/pr5"]);
    let rest = Page {
        after: next,
        ..first
    };
    assert_eq!(selectors(&paged(found, &rest).0), ["r12/pr9"]);
}

#[test]
fn a_pr_two_selectors_found_is_one_member_at_its_place_in_the_queue() {
    let mut found = candidates(&["r12/pr9", "r12/pr3", "r12/pr9", "r12/pr5"]);
    found[0].queue_position = Some(0);
    found[3].queue_position = Some(1);
    let (shown, total, _) = paged(found.clone(), &Page::default());
    assert_eq!(selectors(&shown), ["r12/pr9", "r12/pr5", "r12/pr3"]);
    assert_eq!(total, 3);
    let page = Page {
        limit: Some(1),
        after: None,
    };
    let mut after = None;
    let mut seen = Vec::new();
    for _ in 0..4 {
        let page = Page { after, ..page };
        let (shown, _, next) = paged(found.clone(), &page);
        seen.extend(selectors(&shown));
        after = next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(seen, ["r12/pr9", "r12/pr5", "r12/pr3"]);
}

#[test]
fn a_page_after_a_pr_that_left_the_queue_starts_again_at_the_queue() {
    let mut found = candidates(&["r12/pr9", "r12/pr5", "r12/pr3", "r4/pr2"]);
    found[0].queue_position = Some(1);
    found[1].queue_position = Some(0);
    found[3].queue_position = Some(0);
    let page = |after: &str| Page {
        limit: Some(2),
        after: Some(after.parse().unwrap()),
    };
    // r12/pr7 was the queue's first PR when the last page ended with it.
    let (shown, _, _) = paged(found.clone(), &page("r12/pr7"));
    assert_eq!(selectors(&shown), ["r12/pr5", "r12/pr9"]);
    // A queue elsewhere leaves a page after an owner without one in place.
    let (shown, _, _) = paged(found, &page("r8/pr1"));
    assert_eq!(selectors(&shown), ["r12/pr5", "r12/pr9"]);
}
