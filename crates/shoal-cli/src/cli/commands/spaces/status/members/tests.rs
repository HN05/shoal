use shoal_ids::space_ids::SpaceId;
use shoal_protocol::entities::Resolved;

use super::*;

fn space(selector: &str, name: &str) -> Resolved {
    Resolved {
        selector: selector.parse().unwrap(),
        entity: Entity::Space {
            id: SpaceId::from(name.to_owned()),
            name: name.into(),
        },
    }
}

#[test]
fn a_page_ends_with_how_many_it_shows_and_where_the_next_starts() {
    let members = Members {
        members: vec![space("s6", "six"), space("s5", "five")],
        total: 3,
        next: Some("s5".parse().unwrap()),
        partial: Vec::new(),
    };
    assert_eq!(
        lines(&members),
        ["s6  six", "s5  five", "2 of 3 shown; more with --after s5"]
    );
}

#[test]
fn the_last_page_names_no_next() {
    let members = Members {
        members: vec![space("s3", "three")],
        total: 1,
        next: None,
        partial: Vec::new(),
    };
    assert_eq!(lines(&members), ["s3  three"]);
}
