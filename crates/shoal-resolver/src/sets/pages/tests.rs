use shoal_protocol::entities::Entity;

use super::*;

fn candidates(texts: &[&str]) -> Vec<Candidate> {
    (texts.iter())
        .map(|text| Candidate {
            shared: None,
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
