use super::*;

#[test]
fn only_a_removal_takes_the_spaces_below() {
    let removing = Removing::default();
    let (removed, converted) = (SpaceId::from("removed"), SpaceId::from("converted"));
    let _removal = removing.reserve(&removed).unwrap();
    let _conversion = removing.reserve_converting(&converted).unwrap();
    assert!(removing.takes_below(&removed));
    assert!(!removing.takes_below(&converted));
    assert!(removing.reserved(&converted));
}

#[test]
fn a_refused_reservation_leaves_the_one_it_found() {
    let removing = Removing::default();
    let (removed, converted) = (SpaceId::from("removed"), SpaceId::from("converted"));
    let _removal = removing.reserve(&removed).unwrap();
    let _conversion = removing.reserve_converting(&converted).unwrap();
    assert!(removing.reserve_converting(&removed).is_err());
    assert!(removing.reserve(&converted).is_err());
    assert!(removing.takes_below(&removed));
    assert!(!removing.takes_below(&converted));
}
