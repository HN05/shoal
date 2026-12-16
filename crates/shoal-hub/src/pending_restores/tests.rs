use super::*;
use shoal_protocol::hub::notices::NoticeId;

#[test]
fn an_accepted_claim_needs_a_full_reply_but_a_refusal_can_release_a_matching_prefix() {
    let space = SpaceId::from("chat");
    let id = |number| NoticeId {
        sender: shoal_ids::member_ids::MemberId::from("desk"),
        number,
    };
    let pending = Deferred::from([(space.clone(), vec![id(1), id(2)])]);
    let first = Reservations::from([(space.clone(), vec![(id(1), 11)])]);
    let both = Reservations::from([(space.clone(), vec![(id(1), 11), (id(2), 12)])]);
    let answer = |accepted, orders| confirmed(pending.clone(), accepted, orders);
    assert_eq!(
        answer(std::slice::from_ref(&space), first.clone()),
        Reservations::new()
    );
    assert_eq!(answer(&[], first.clone()), first);
    let wrong = Reservations::from([(space.clone(), vec![(id(2), 12)])]);
    assert_eq!(answer(&[], wrong), Reservations::new());
    assert_eq!(answer(&[], both.clone()), both);
    assert_eq!(answer(std::slice::from_ref(&space), both.clone()), both);
}
