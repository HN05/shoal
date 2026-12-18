use shoal_rex::ClientId;

use super::{Sizing, Step};

#[test]
fn a_viewer_watches_an_owned_block_until_its_person_types() {
    let other = ClientId::new("client:other");
    let (mut sizing, steps) = Sizing::opened(Some(&other));
    assert_eq!((sizing, steps), (Sizing::Passive, &[][..]));
    assert_eq!(sizing.resized(), []);
    assert_eq!(sizing.typed(), [Step::Claim, Step::Resize]);
    assert_eq!(sizing.typed(), []);
    assert_eq!(sizing.resized(), [Step::Resize]);
}

#[test]
fn a_viewer_takes_a_block_nobody_owns() {
    assert_eq!(
        Sizing::opened(None),
        (Sizing::Active, &[Step::Claim, Step::Resize][..])
    );
    let me = ClientId::new("client:me");
    let other = ClientId::new("client:other");
    let mut sizing = Sizing::Active;
    assert_eq!(sizing.owner_changed(Some(&other), Some(&me)), []);
    assert_eq!(sizing, Sizing::Passive);
    assert_eq!(
        sizing.owner_changed(None, Some(&me)),
        [Step::Claim, Step::Resize]
    );
    assert_eq!(sizing.owner_changed(Some(&me), Some(&me)), []);
    assert_eq!(sizing, Sizing::Active);
}
