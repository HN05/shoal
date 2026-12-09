use shoal_protocol::time::UnixTime;

use super::*;
use crate::identity::Identity;

/// A database whose membership is of the member `laptop`, named `laptop`.
fn joined() -> rusqlite::Connection {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let key = KeyPair::generate().unwrap();
    let joined = Joined {
        membership: Membership {
            member: MemberId::from("laptop".to_owned()),
            number: MemberNumber::default(),
            name: "laptop".into(),
            through: Route::Command(vec!["true".into()]),
            joined_at: UnixTime::from_seconds(0),
        },
        hub_key: Identity::new(&key).unwrap().public,
        key,
        revoked: false,
    };
    let tx = crate::test_support::write(&mut db).unwrap();
    save(&tx, &joined).unwrap();
    tx.commit().unwrap();
    db
}

/// What `change` leaves of the membership's number and name.
fn after(db: &mut rusqlite::Connection, change: impl FnOnce(&Write<'_>)) -> (u32, String) {
    let tx = crate::test_support::write(db).unwrap();
    change(&tx);
    let membership = load(&tx.state()).unwrap().membership;
    (membership.number.get(), membership.name)
}

#[test]
fn a_welcome_gives_the_membership_the_hub_s_number_and_name() {
    let mut db = joined();
    let laptop = MemberId::from("laptop".to_owned());
    let welcomed = after(&mut db, |tx| {
        welcomed(tx, &laptop, MemberNumber::new(2), "desk", LinkNumber(1)).unwrap();
    });
    assert_eq!(welcomed, (2, "desk".into()));
}

#[test]
fn a_rename_changes_only_the_membership_it_names() {
    let mut db = joined();
    let laptop = MemberId::from("laptop".to_owned());
    let other = MemberId::from("other".to_owned());
    let renamed = after(&mut db, |tx| {
        let link = LinkNumber(1);
        welcomed(tx, &laptop, MemberNumber::default(), "laptop", link).unwrap();
        named(tx, &laptop, "desk", link, 1).unwrap();
        named(tx, &other, "phone", link, 1).unwrap();
    });
    assert_eq!(renamed, (0, "desk".into()));
}

#[test]
fn the_hub_s_restart_lasts_until_it_welcomes_the_machine_again() {
    let mut db = joined();
    let laptop = MemberId::from("laptop".to_owned());
    let since = UnixTime::from_seconds(5);
    let tx = crate::test_support::write(&mut db).unwrap();
    hub_restarts(&tx, since).unwrap();
    assert_eq!(hub_restarting_since(&tx.state()), Some(since));
    welcomed(
        &tx,
        &laptop,
        MemberNumber::default(),
        "laptop",
        LinkNumber(2),
    )
    .unwrap();
    assert_eq!(hub_restarting_since(&tx.state()), None);
}

/// Memberships through a URL and through a command, the latter revoked,
/// and one whose hub said it restarts.
pub(super) fn memberships() -> Vec<StoredMembership> {
    let through_url = StoredMembership {
        member: MemberId::from("laptop".to_owned()),
        number: MemberNumber::new(2),
        name: "laptop".into(),
        joined_at: UnixTime::from_seconds(1),
        key: KeyPair::from(vec![0x30, 0x51, 0x02]),
        hub_key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
            .parse()
            .unwrap(),
        through: Route::Url("https://hub.example.com".parse().unwrap()),
        revoked: false,
        name_link: Some(4),
        name_revision: 3,
        hub_restarting_since: None,
    };
    let through_command = StoredMembership {
        member: MemberId::from("desk".to_owned()),
        number: MemberNumber::new(0),
        name: "desk".into(),
        key: KeyPair::from(vec![0]),
        through: Route::Command(
            ["ssh", "hub", "shoal", "hub", "relay"]
                .map(String::from)
                .into(),
        ),
        revoked: true,
        name_link: None,
        name_revision: 0,
        ..through_url.clone()
    };
    let hub_restarting = StoredMembership {
        member: MemberId::from("studio".to_owned()),
        hub_restarting_since: Some(UnixTime::from_seconds(5)),
        ..through_url.clone()
    };
    vec![through_url, through_command, hub_restarting]
}
