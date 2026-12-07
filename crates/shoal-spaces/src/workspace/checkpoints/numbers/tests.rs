use super::*;

/// Numberings as their records keep them.
pub(super) fn numberings() -> Vec<Numbering> {
    let numberings = serde_json::json!([{"workspace_id": "work", "last": 3}]);
    serde_json::from_value(numberings).unwrap()
}

#[test]
fn a_workspace_numbers_its_checkpoints_from_one() {
    assert_eq!(after(None), CheckpointNumber::new(1));
    assert_eq!(
        after(Some(CheckpointNumber::new(3))),
        CheckpointNumber::new(4)
    );
}
