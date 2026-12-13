use shoal_protocol::entities::Entity;

use super::*;

fn candidates(texts: &[&str]) -> Vec<Candidate> {
    (texts.iter())
        .map(|text| Candidate {
            thread: None,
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
