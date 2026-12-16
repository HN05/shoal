use super::*;
use shoal_protocol::hub::notices::NoticeId;

#[test]
fn a_reply_only_releases_the_changes_it_confirms_in_full() {
    let space = SpaceId::from("chat");
    let id = |number| NoticeId {
        sender: shoal_ids::member_ids::MemberId::from("desk"),
        number,
    };
    let pending = Deferred::from([(space.clone(), vec![id(1), id(2)])]);
    let first = Reservations::from([(space.clone(), vec![(id(1), 11)])]);
    let both = Reservations::from([(space.clone(), vec![(id(1), 11), (id(2), 12)])]);
    let answer =
        |accepted, orders| confirmed(vec![space.clone()], pending.clone(), accepted, orders);
    assert_eq!(answer(vec![space.clone()], first), Reservations::new());
    assert_eq!(answer(vec![], both.clone()), Reservations::new());
    assert_eq!(answer(vec![space.clone()], both.clone()), both);
}
