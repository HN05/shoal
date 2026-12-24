use rusqlite::Connection;

use super::*;

fn key(byte: u8) -> PublicKey {
    PublicKey::try_from(&[byte; 32][..]).unwrap()
}

fn joined(db: &mut Connection, name: &str, byte: u8) -> MemberId {
    let tx = crate::test_support::write(db).unwrap();
    let id = join(&tx, name, &key(byte)).unwrap();
    tx.commit().unwrap();
    id
}

fn number(db: &mut Connection, id: &MemberId) -> Option<u32> {
    let tx = crate::test_support::write(db).unwrap();
    let member = record::get(&tx.state(), id).cloned();
    member
        .and_then(|member| member.number)
        .map(MemberNumber::get)
}

fn revoked_days_ago(db: &mut Connection, id: &MemberId, days: i64) {
    let at = UnixTime::now() - std::time::Duration::from_secs(days as u64 * 24 * 60 * 60);
    let tx = crate::test_support::write(db).unwrap();
    record::update(&tx, id, |stored| stored.revoked_at = Some(at)).unwrap();
    tx.commit().unwrap();
}

#[test]
fn a_member_takes_the_smallest_number_no_member_holds() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let hub = joined(&mut db, "hub", 1);
    let desk = joined(&mut db, "desk", 2);
    let laptop = joined(&mut db, "laptop", 3);
    assert_eq!(
        [&hub, &desk, &laptop].map(|id| number(&mut db, id)),
        [Some(1), Some(2), Some(3)]
    );
    let tx = crate::test_support::write(&mut db).unwrap();
    record::release_number(&tx, &desk);
    tx.commit().unwrap();
    let phone = joined(&mut db, "phone", 4);
    assert_eq!(number(&mut db, &phone), Some(2));
}

#[test]
fn a_revoked_member_holds_its_number_through_the_quiet_period() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    joined(&mut db, "hub", 1);
    let desk = joined(&mut db, "desk", 2);
    revoked_days_ago(&mut db, &desk, 6);
    let laptop = joined(&mut db, "laptop", 3);
    assert_eq!(number(&mut db, &laptop), Some(3));
    let tx = crate::test_support::write(&mut db).unwrap();
    let listed = revoked(&tx.state(), &key(1), UnixTime::now());
    assert_eq!(
        (listed.iter())
            .map(|revoked| (revoked.member.name.as_str(), revoked.member.number.get()))
            .collect::<Vec<_>>(),
        [("desk", 2)]
    );
    drop(tx);

    revoked_days_ago(&mut db, &desk, 8);
    let phone = joined(&mut db, "phone", 4);
    assert_eq!(number(&mut db, &phone), Some(2));
    assert_eq!(number(&mut db, &desk), None);
    let tx = crate::test_support::write(&mut db).unwrap();
    assert!(revoked(&tx.state(), &key(1), UnixTime::now()).is_empty());
}

#[test]
fn a_selector_of_digits_selects_by_number_and_never_by_name() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    joined(&mut db, "hub", 1);
    let desk = joined(&mut db, "desk", 2);
    joined(&mut db, "3", 3);
    let tx = crate::test_support::write(&mut db).unwrap();
    assert_eq!(select(&tx.state(), "2", &key(1)).unwrap().id, desk);
    assert_eq!(select(&tx.state(), "desk", &key(1)).unwrap().id, desk);
    assert_eq!(select(&tx.state(), "3", &key(1)).unwrap().name, "3");
    assert!(select(&tx.state(), "4", &key(1)).is_err());
    assert!(select(&tx.state(), "99999999999", &key(1)).is_err());
}

#[test]
fn the_hubs_own_machine_is_the_member_of_its_key_until_revoked() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    joined(&mut db, "desk", 2);
    let hub = joined(&mut db, "hub", 1);
    let own_of = |db: &mut Connection, byte| {
        let tx = crate::test_support::write(db).unwrap();
        own(&tx.state(), &key(byte))
    };
    assert_eq!(own_of(&mut db, 1), Some(hub.clone()));
    assert_eq!(own_of(&mut db, 3), None);
    revoked_days_ago(&mut db, &hub, 0);
    assert_eq!(own_of(&mut db, 1), None);
}

#[test]
fn the_hubs_own_host_name_of_digits_takes_a_suffix() {
    assert_eq!(own_name("1234"), "1234-1");
}

#[test]
fn the_hubs_own_host_name_of_a_selectors_shape_takes_a_suffix() {
    assert_eq!(own_name("m2"), "m2-1");
}

#[test]
fn a_name_reads_as_a_name_unless_it_reads_as_a_number_or_selector() {
    assert_eq!(unselectable_name("studio 2"), None);
    let refused = [("12", "number"), ("m2", "selector")];
    for (name, reads_as) in refused {
        let why = unselectable_name(name).unwrap_or_default();
        assert!(why.contains(reads_as), "{name}: {why}");
    }
}

fn own_name(host: &str) -> String {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = crate::test_support::write(&mut db).unwrap();
    record_own(&tx, &key(1), host).unwrap();
    let own = list(&tx.state(), &key(1));
    assert_eq!(own[0].number.get(), 1);
    own[0].name.clone()
}

fn row(id: &str, number: Option<u32>, revoked_at: Option<i64>) -> HubMember {
    HubMember {
        id: MemberId::from(id.to_owned()),
        number: number.map(MemberNumber::new),
        key: key(id.as_bytes()[0]),
        battery: None,
        availability: AvailabilitySetting::Auto,
        stored: StoredMember {
            revoked_at: revoked_at.map(UnixTime::from_seconds),
            ..StoredMember::new(id, UnixTime::from_seconds(0))
        },
    }
}

#[test]
fn only_a_numbered_member_revoked_before_the_quiet_period_gives_its_number_up() {
    let rows = [
        row("quiet", Some(1), Some(5)),
        row("recent", Some(2), Some(10)),
        row("released", None, Some(5)),
        row("admitted", Some(3), None),
    ];
    let quiet = quiet_numbers(&rows.each_ref(), UnixTime::from_seconds(10));
    assert_eq!(quiet, [&MemberId::from("quiet".to_owned())]);
}

#[test]
fn the_hub_s_own_machine_comes_first_then_the_others_by_number() {
    let rows = vec![
        row("desk", Some(2), None),
        row("server", Some(3), None),
        row("laptop", Some(1), None),
        row("gone", Some(4), Some(1)),
    ];
    let own = key(b's');
    let admitted = in_order(&rows, &own, |recorded| recorded.revoked_at.is_none());
    let ids: Vec<_> = admitted
        .iter()
        .map(|recorded| recorded.member.id.as_str())
        .collect();
    assert_eq!(ids, ["server", "laptop", "desk"]);
}

#[test]
fn a_name_is_held_by_another_member_the_hub_has_not_revoked() {
    let rows = [row("desk", Some(1), None), row("old", None, Some(1))];
    let laptop = MemberId::from("laptop".to_owned());
    assert!(holds_name(&rows, "desk", &laptop));
    assert!(!holds_name(
        &rows,
        "desk",
        &MemberId::from("desk".to_owned())
    ));
    assert!(!holds_name(&rows, "old", &laptop));
}
