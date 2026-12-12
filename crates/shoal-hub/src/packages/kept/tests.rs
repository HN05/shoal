use super::*;

fn space() -> SpaceId {
    SpaceId::from("plan".to_owned())
}

fn package(of: &str, built_at: i64) -> KeptPackage {
    KeptPackage {
        member: MemberId::from(of.to_owned()),
        built_at: UnixTime::from_seconds(built_at),
        size: 1,
        kept_at: UnixTime::from_seconds(built_at),
        start: None,
    }
}

fn database() -> rusqlite::Connection {
    let mut db = crate::test_support::with_machines(&["laptop", "desk"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let fields = serde_json::json!({"name": "plan"});
    crate::test_support::record_listed_space(&tx, "laptop", ("plan", 1), &fields).unwrap();
    tx.commit().unwrap();
    db
}

#[test]
fn a_package_of_its_space_s_machine_is_kept_and_replaced_by_its_later_ones() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    keep(&tx, &space(), package("laptop", 1), false).unwrap();
    keep(&tx, &space(), package("laptop", 2), true).unwrap();
    let kept = of_space(&tx.state(), &space()).unwrap().unwrap();
    assert_eq!(
        (kept.state, kept.package.built_at),
        (KeptState::HandedOver, UnixTime::from_seconds(2))
    );
    assert!(keep(&tx, &space(), package("laptop", 1), false).is_err());
    assert_eq!(all(&tx.state()).unwrap().len(), 1);
}

#[test]
fn a_package_goes_with_its_space_s_listing() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    keep(&tx, &space(), package("laptop", 1), false).unwrap();
    let listing = shoal_store::Key::new(space().as_str());
    tx.remove(&crate::directory::stored::ListingWriter::new(), &listing);
    tx.commit().unwrap();
    let tx = crate::test_support::write(&mut db).unwrap();
    assert!(all(&tx.state()).unwrap().is_empty());
}

#[test]
fn a_listing_under_another_machine_drops_the_package_and_another_keeps_it() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    keep(&tx, &space(), package("laptop", 1), false).unwrap();
    let laptop = MemberId::from("laptop".to_owned());
    assert!(!listed(&tx, &space(), Some(&laptop)).unwrap());
    let desk = MemberId::from("desk".to_owned());
    assert!(listed(&tx, &space(), Some(&desk)).unwrap());
    assert!(of_space(&tx.state(), &space()).unwrap().is_none());
}

/// A takeover through the pool continues from the package, so its machine's
/// report that it is out of risk keeps it, as it keeps a hand-over's.
#[test]
fn a_package_held_for_a_takeover_outlives_its_machine_s_return() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    keep(&tx, &space(), package("laptop", 1), false).unwrap();
    hold_for_handover(&tx, &space(), &MemberId::from("desk".to_owned())).unwrap();
    let held = of_space(&tx.state(), &space()).unwrap().unwrap();
    assert_eq!(
        held.state,
        KeptState::Kept,
        "another machine's word holds nothing"
    );
    hold_for_handover(&tx, &space(), &MemberId::from("laptop".to_owned())).unwrap();
    let laptop = MemberId::from("laptop".to_owned());
    let back = Change::NotAtRisk { out_of_risk: true };
    assert_eq!(change_of(&tx, &laptop, back).unwrap(), 0);
    let held = of_space(&tx.state(), &space()).unwrap().unwrap();
    assert_eq!(held.state, KeptState::HandedOver);
}
