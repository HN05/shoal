use shoal_ids::space_ids::SpaceId;

use super::{Step, all, forget, of, set};

#[test]
fn a_step_replaces_the_one_before_and_reads_back_until_forgotten() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let space = SpaceId::from("pooled".to_owned());
    set(&tx, &space, Step::Claiming).unwrap();
    set(&tx, &space, Step::Claimed).unwrap();
    assert_eq!(of(&tx, &space).unwrap(), Some(Step::Claimed));
    assert_eq!(all(&tx).unwrap(), vec![(space.clone(), Step::Claimed)]);
    forget(&tx, &space).unwrap();
    assert_eq!(of(&tx, &space).unwrap(), None);
}
