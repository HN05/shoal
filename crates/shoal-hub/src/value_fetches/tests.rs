use super::*;

fn fetch(setting: &str, member: Option<(&str, Option<i64>)>, last_at: i64) -> Named {
    let member = member.map(|(name, revoked_at)| StoredMember {
        revoked_at: revoked_at.map(UnixTime::from_seconds),
        ..StoredMember::new(name, UnixTime::from_seconds(0))
    });
    let stored = StoredFetch {
        requester: MemberId::from("laptop".to_owned()),
        machine: MemberId::from("desk".to_owned()),
        setting: setting.to_owned(),
        first_at: UnixTime::from_seconds(0),
        last_at: UnixTime::from_seconds(last_at),
    };
    (setting.to_owned(), member, stored)
}

#[test]
fn a_machine_sees_the_fetches_of_machines_the_hub_has_not_revoked_by_setting() {
    let rows = vec![
        fetch("token", Some(("laptop", None)), 3),
        fetch("key", Some(("server", None)), 2),
        fetch("key", Some(("desk", None)), 1),
        fetch("key", Some(("old", Some(1))), 4),
        fetch("key", None, 5),
    ];
    let from: Vec<_> = (fetched_from(rows).into_iter())
        .map(|fetched| (fetched.setting, fetched.requester))
        .collect();
    let expected = [("key", "desk"), ("key", "server"), ("token", "laptop")];
    assert_eq!(from, expected.map(|(s, r)| (s.to_owned(), r.to_owned())));
}

#[test]
fn a_requester_sees_its_fetches_from_machines_the_hub_knows_by_setting() {
    let rows = vec![
        fetch("token", Some(("server", Some(1))), 3),
        fetch("key", Some(("desk", None)), 1),
        fetch("key", None, 5),
    ];
    let of: Vec<_> = (fetched(rows).into_iter())
        .map(|fetched| (fetched.setting, fetched.machine))
        .collect();
    let expected = [("key", "desk"), ("token", "server")];
    assert_eq!(of, expected.map(|(s, m)| (s.to_owned(), m.to_owned())));
}
