use super::*;

#[test]
fn only_a_removal_takes_the_spaces_below() {
    let removing = Removing::default();
    let (removed, converted) = (SpaceId::from("removed"), SpaceId::from("converted"));
    let _removal = removing.reserve(&removed).unwrap();
    let _conversion = removing.reserve_converting(&converted).unwrap();
    assert!(removing.removes(&removed));
    assert!(!removing.removes(&converted));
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
    assert!(removing.removes(&removed));
    assert!(!removing.removes(&converted));
}

#[tokio::test]
async fn a_wait_for_a_removal_ends_with_its_reservation_alone() {
    let removing = Removing::default();
    let (removed, converted) = (SpaceId::from("removed"), SpaceId::from("converted"));
    let _conversion = removing.reserve_converting(&converted).unwrap();
    removing.settled(&converted).await;
    let removal = removing.reserve(&removed).unwrap();
    let mut settled = std::pin::pin!(removing.settled(&removed));
    assert!(futures_util::FutureExt::now_or_never(settled.as_mut()).is_none());
    drop(removal);
    settled.await;
}
