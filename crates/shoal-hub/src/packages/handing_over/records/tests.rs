use super::*;
use crate::test_support::with_machines;

fn space(id: &str) -> SpaceId {
    SpaceId::from(id.to_owned())
}

#[test]
fn a_hand_over_records_its_state_by_space_and_ends_once_the_machine_is_back() {
    let mut db = with_machines(&[]);
    let tx = crate::test_support::write(&mut db).unwrap();
    for id in ["fix", "plan"] {
        shoal_store::test_support::seeds::bare_space(&tx, &space(id)).unwrap();
    }
    let at = UnixTime::from_seconds(1);
    for id in ["fix", "plan"] {
        change(&tx, &space(id), Event::Begin { at }).unwrap();
    }
    change(&tx, &space("plan"), Event::Stays).unwrap();
    assert_eq!(
        state(&tx.state(), &space("fix")).unwrap(),
        Some(HandingState::Packaging)
    );
    let stayed = spaces(&tx.state(), |state| state == HandingState::Stayed).unwrap();
    assert_eq!(stayed, HashSet::from([space("plan")]));
    let back = change_each(&tx, |_| true, Event::Back).unwrap();
    assert_eq!(back.len(), 2);
    assert_eq!(state(&tx.state(), &space("plan")).unwrap(), None);
}
