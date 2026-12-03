use super::*;

fn member(id: &str) -> MemberId {
    MemberId::from(id.to_owned())
}

fn package(of: &str, built_at: i64) -> KeptPackage {
    KeptPackage {
        member: member(of),
        built_at: UnixTime::from_seconds(built_at),
        size: 1,
        kept_at: UnixTime::from_seconds(built_at),
        within: None,
        start: None,
    }
}

#[test]
fn a_package_stays_only_while_the_directory_lists_its_space_under_its_machine() {
    let kept = package("laptop", 1);
    let keeps = |owner: Option<&str>| {
        let owner = owner.map(member);
        keeps(KeptState::HandedOver, &kept, Change::Listed(owner.as_ref()))
    };
    assert!(keeps(Some("laptop")));
    // Moved, taken over or handed over to another machine.
    assert!(!keeps(Some("desk")));
    // Ended on its machine.
    assert!(!keeps(None));
}

#[test]
fn a_retirement_or_a_revocation_drops_only_its_machine_s_package() {
    let kept = package("laptop", 1);
    let (laptop, desk) = (member("laptop"), member("desk"));
    assert!(!keeps(KeptState::Kept, &kept, Change::Retired(&laptop)));
    assert!(keeps(KeptState::Kept, &kept, Change::Retired(&desk)));
    assert!(!keeps(KeptState::HandedOver, &kept, Change::Revoked));
}

#[test]
fn a_machine_out_of_risk_keeps_only_what_a_hand_over_sent() {
    let kept = package("desk", 1);
    let not_at_risk = |out_of_risk| Change::NotAtRisk { out_of_risk };
    assert!(!keeps(KeptState::Kept, &kept, not_at_risk(true)));
    assert!(keeps(KeptState::HandedOver, &kept, not_at_risk(true)));
    assert!(keeps(KeptState::Kept, &kept, not_at_risk(false)));
}

#[test]
fn a_package_built_before_the_one_kept_of_its_machine_is_refused() {
    let kept = package("laptop", 10);
    let laptop = member("laptop");
    let older = (&laptop, UnixTime::from_seconds(5));
    assert!(arrived(Some((KeptState::Kept, &kept)), older, true).is_err());
    let same_second = (&laptop, UnixTime::from_seconds(10));
    let arrived = arrived(Some((KeptState::Kept, &kept)), same_second, false);
    assert_eq!(arrived.unwrap(), KeptState::Kept);
}

#[test]
fn a_hand_over_s_package_and_its_machine_s_later_ones_stay_handed_over() {
    let laptop = member("laptop");
    let later = (&laptop, UnixTime::from_seconds(20));
    assert_eq!(arrived(None, later, true).unwrap(), KeptState::HandedOver);
    let handed = package("laptop", 10);
    let kept = Some((KeptState::HandedOver, &handed));
    assert_eq!(arrived(kept, later, false).unwrap(), KeptState::HandedOver);
    // Another machine's package starts afresh.
    let desk = member("desk");
    let other = (&desk, UnixTime::from_seconds(5));
    assert_eq!(arrived(kept, other, false).unwrap(), KeptState::Kept);
}

mod properties;
