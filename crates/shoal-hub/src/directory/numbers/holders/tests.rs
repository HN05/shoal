use super::*;

fn member(id: &str) -> MemberId {
    MemberId::from(id.to_owned())
}

fn space(id: &str) -> SpaceId {
    SpaceId::from(id.to_owned())
}

fn holding(member_id: &str, space_id: &str, number: u32) -> Holding {
    Holding {
        member: member(member_id),
        space: space(space_id),
        number: SpaceNumber::new(number),
    }
}

fn kept(number: u32, member_id: &str, space_id: Option<&str>, reserved: Option<u32>) -> Kept {
    Kept {
        number: SpaceNumber::new(number),
        member: member(member_id),
        space: space_id.map(space),
        reserved: reserved.map(SpaceNumber::new),
    }
}

#[test]
fn the_smallest_free_number_skips_what_any_holder_holds() {
    let holders = Holders {
        listed: vec![holding("desk", "a", 1)],
        copies: vec![holding("laptop", "a", 3)],
        kept: vec![kept(2, "desk", None, None)],
        reserved: vec![(member("laptop"), SpaceNumber::new(4))],
        pooled: vec![("pooled".to_owned().into(), SpaceNumber::new(5))],
    };
    assert_eq!(holders.smallest_free(), SpaceNumber::new(6));
}

#[test]
fn a_number_is_held_elsewhere_by_another_machine_s_space_unless_the_hub_renumbers_it() {
    let mut holders = Holders {
        listed: vec![holding("desk", "a", 1), holding("laptop", "b", 1)],
        ..Holders::default()
    };
    let one = SpaceNumber::new(1);
    assert!(holders.held_elsewhere(&member("laptop"), &space("b"), one));
    holders.kept.push(kept(2, "desk", Some("a"), None));
    assert!(!holders.held_elsewhere(&member("laptop"), &space("b"), one));
}

#[test]
fn another_machine_s_copy_of_the_same_space_holds_no_number_elsewhere() {
    let holders = Holders {
        listed: vec![holding("laptop", "b", 1)],
        copies: vec![holding("desk", "b", 1)],
        ..Holders::default()
    };
    let one = SpaceNumber::new(1);
    assert!(!holders.held_elsewhere(&member("laptop"), &space("b"), one));
    assert!(holders.held_elsewhere(&member("laptop"), &space("c"), one));
}

#[test]
fn a_reserved_number_another_machine_holds_waits_for_a_new_one_until_the_hub_keeps_it() {
    let mut holders = Holders {
        listed: vec![holding("desk", "a", 4)],
        reserved: vec![
            (member("laptop"), SpaceNumber::new(4)),
            (member("laptop"), SpaceNumber::new(6)),
        ],
        ..Holders::default()
    };
    let laptop = member("laptop");
    assert_eq!(
        holders.reserved_held_elsewhere(&laptop),
        [SpaceNumber::new(4)]
    );
    holders.kept.push(kept(7, "laptop", None, Some(4)));
    assert!(holders.reserved_held_elsewhere(&laptop).is_empty());
}

#[test]
fn the_hub_replaces_what_it_keeps_for_a_machine_that_holds_it_without_a_listed_space() {
    let holders = Holders {
        copies: vec![holding("laptop", "a", 2)],
        kept: vec![
            kept(2, "laptop", Some("b"), None),
            kept(3, "laptop", None, None),
            kept(4, "desk", None, None),
            kept(5, "laptop", None, None),
        ],
        reserved: vec![
            (member("laptop"), SpaceNumber::new(3)),
            (member("desk"), SpaceNumber::new(5)),
        ],
        ..Holders::default()
    };
    let replaced = holders.replaced_for(&member("laptop"));
    assert_eq!(
        replaced,
        [
            kept(2, "laptop", Some("b"), None),
            kept(3, "laptop", None, None)
        ]
    );
}

#[test]
fn a_pooled_space_holds_its_number_against_every_other_space() {
    let holders = Holders {
        pooled: vec![("pooled".to_owned().into(), SpaceNumber::new(7))],
        ..Holders::default()
    };
    let other = "other".to_owned().into();
    assert!(holders.held_elsewhere(&member("desk"), &other, SpaceNumber::new(7)));
    let own = "pooled".to_owned().into();
    assert!(!holders.held_elsewhere(&member("desk"), &own, SpaceNumber::new(7)));
}
