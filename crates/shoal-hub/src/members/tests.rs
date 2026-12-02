use rusqlite::Connection;

use super::*;

fn key(byte: u8) -> PublicKey {
    PublicKey::try_from(&[byte; 32][..]).unwrap()
}

fn joined(db: &mut Connection, name: &str, byte: u8) -> MemberId {
    let tx = shoal_store::test_support::write(db).unwrap();
    let id = join(&tx, MemberKind::Machine, name, &key(byte)).unwrap();
    tx.commit().unwrap();
    id
}

fn number(db: &Connection, id: &MemberId) -> Option<u32> {
    db.query_row("SELECT number FROM hub_members WHERE id=?1", [id], |row| {
        row.get(0)
    })
    .unwrap()
}

/// Record that the hub revoked `id` `days` days ago.
fn revoked_days_ago(db: &mut Connection, id: &MemberId, days: i64) {
    let at = UnixTime::now() - std::time::Duration::from_secs(days as u64 * 24 * 60 * 60);
    let tx = shoal_store::test_support::write(db).unwrap();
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
        [&hub, &desk, &laptop].map(|id| number(&db, id)),
        [Some(1), Some(2), Some(3)]
    );
    db.execute("UPDATE hub_members SET number=NULL WHERE id=?1", [&desk])
        .unwrap();
    let phone = joined(&mut db, "phone", 4);
    assert_eq!(number(&db, &phone), Some(2));
}

#[test]
fn a_revoked_member_holds_its_number_through_the_quiet_period() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    joined(&mut db, "hub", 1);
    let desk = joined(&mut db, "desk", 2);
    revoked_days_ago(&mut db, &desk, 6);
    let laptop = joined(&mut db, "laptop", 3);
    assert_eq!(number(&db, &laptop), Some(3));
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let listed = revoked(&tx, &key(1), UnixTime::now()).unwrap();
    assert_eq!(
        (listed.iter())
            .map(|revoked| (revoked.member.name.as_str(), revoked.member.number.get()))
            .collect::<Vec<_>>(),
        [("desk", 2)]
    );
    drop(tx);

    revoked_days_ago(&mut db, &desk, 8);
    let phone = joined(&mut db, "phone", 4);
    assert_eq!(number(&db, &phone), Some(2));
    assert_eq!(number(&db, &desk), None);
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    assert!(revoked(&tx, &key(1), UnixTime::now()).unwrap().is_empty());
}

#[test]
fn a_selector_of_digits_selects_by_number_and_never_by_name() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    joined(&mut db, "hub", 1);
    let desk = joined(&mut db, "desk", 2);
    joined(&mut db, "3", 3);
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    assert_eq!(select(&tx, "2", &key(1)).unwrap().id, desk);
    assert_eq!(select(&tx, "desk", &key(1)).unwrap().id, desk);
    assert_eq!(select(&tx, "3", &key(1)).unwrap().name, "3");
    assert!(select(&tx, "4", &key(1)).is_err());
    assert!(select(&tx, "99999999999", &key(1)).is_err());
}

#[test]
fn the_hubs_own_host_name_of_digits_takes_a_suffix() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    record_own(&tx, &key(1), "1234").unwrap();
    let own = list(&tx, &key(1)).unwrap();
    assert_eq!(own[0].name, "1234-1");
    assert_eq!(own[0].number.get(), 1);
}

#[test]
fn only_a_numbered_member_revoked_before_the_quiet_period_gives_its_number_up() {
    let row = |id: &str, number: Option<u32>, revoked_at: Option<i64>| record::MemberRow {
        id: MemberId::from(id.to_owned()),
        number: number.map(MemberNumber::new),
        kind: MemberKind::Machine,
        key: key(1),
        stored: StoredMember {
            revoked_at: revoked_at.map(UnixTime::from_seconds),
            ..StoredMember::new(id, UnixTime::from_seconds(0))
        },
    };
    let rows = [
        row("quiet", Some(1), Some(5)),
        row("recent", Some(2), Some(10)),
        row("released", None, Some(5)),
        row("admitted", Some(3), None),
    ];
    let quiet = quiet_numbers(&rows, UnixTime::from_seconds(10));
    assert_eq!(quiet, [&MemberId::from("quiet".to_owned())]);
}
