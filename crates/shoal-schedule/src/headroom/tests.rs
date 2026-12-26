use super::*;

#[test]
fn room_ends_at_the_level_and_never_below_it() {
    assert_eq!(Room::below(90, 1000, 400), Room::Bytes(300));
    assert_eq!(Room::below(90, 1000, 100), Room::Bytes(0));
    assert_eq!(Room::below(90, 1000, 20), Room::Bytes(0));
}

#[test]
fn the_tighter_side_decides_and_an_unread_one_leaves_it_unknown() {
    let cases = [
        (Room::Bytes(300), Room::Bytes(200), Some(200)),
        (Room::Bytes(100), Room::Bytes(200), Some(100)),
        (Room::Bytes(300), Room::Unlimited, Some(300)),
        (Room::Bytes(300), Room::Unread, None),
        (Room::Unread, Room::Bytes(200), None),
    ];
    for (host, work, least) in cases {
        let at = Instant::now();
        assert_eq!(
            Headroom { at, host, work }.least(),
            least,
            "{host:?} {work:?}"
        );
    }
}
