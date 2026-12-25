use shoal_ids::member_ids::MemberNumber;

use super::*;

fn alone() -> Selectable {
    Selectable::Alone(Box::new(Member::alone("desk".to_owned())))
}

fn member(id: &str, number: u32) -> Member {
    Member {
        number: MemberNumber::new(number),
        name: id.to_owned(),
        ..Member::unlisted(MemberId::from(id.to_owned()))
    }
}

fn network() -> Selectable {
    Selectable::Network {
        here: MemberId::from("desk".to_owned()),
        machines: vec![member("desk", 1), member("laptop", 2)],
    }
}

#[test]
fn a_machine_in_no_network_is_named_by_its_name_or_id() {
    let id = Member::alone_id();
    for named in ["desk", id.as_str()] {
        let Named { machine, own } = alone().named(named).unwrap();
        assert!(own, "{named}");
        assert_eq!(machine.name, "desk", "{named}");
        assert!(machine.connected, "{named}");
    }
}

#[test]
fn a_machine_in_no_network_has_no_number() {
    for named in ["m1", "m0", "0"] {
        let refused = format!("{:#}", alone().named(named).err().unwrap());
        assert!(
            refused.contains("machines have numbers only in a network"),
            "{refused}"
        );
        assert!(refused.contains("m. names this machine"), "{refused}");
        assert!(!refused.contains("--machine"), "{refused}");
    }
    assert_eq!(
        Member::alone("desk".to_owned()).selector(),
        shoal_selectors::Selector::ThisMachine
    );
}

#[test]
fn a_network_names_this_machine_and_the_others() {
    assert!(network().named("m1").unwrap().own);
    let Named { machine, own } = network().named("m2").unwrap();
    assert!(!own);
    assert_eq!(machine.name, "laptop");
    let refused = format!("{:#}", network().named("m3").err().unwrap());
    assert!(refused.contains("no machine m3"), "{refused}");
}
