use super::ForeignFollowUps;

#[derive(Debug, PartialEq)]
struct Provided(u32);

#[derive(Debug, PartialEq)]
struct Other(u32);

#[test]
fn the_provider_takes_back_its_follow_ups() {
    let carried = ForeignFollowUps::new(Provided(7));

    assert_eq!(carried.into_inner::<Provided>().unwrap(), Provided(7));
}

#[test]
fn another_type_leaves_the_follow_ups_carried() {
    let carried = ForeignFollowUps::new(Provided(7));

    let kept = carried.into_inner::<Other>().unwrap_err();

    assert_eq!(kept, ForeignFollowUps::new(Provided(7)));
}

#[test]
fn follow_ups_compare_by_type_and_value() {
    let carried = ForeignFollowUps::new(Provided(7));

    assert_ne!(carried, ForeignFollowUps::new(Provided(8)));
    assert_ne!(carried, ForeignFollowUps::new(Other(7)));
}
