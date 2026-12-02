use super::*;

pub(super) fn numberings() -> Vec<Numbering> {
    vec![Numbering {
        last: CheckpointNumber::new(3),
    }]
}

#[test]
fn a_workspace_numbers_its_checkpoints_from_one() {
    assert_eq!(after(None), CheckpointNumber::new(1));
    assert_eq!(
        after(Some(CheckpointNumber::new(3))),
        CheckpointNumber::new(4)
    );
}
