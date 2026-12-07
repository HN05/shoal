use super::*;

/// Spaces a move left here as their records keep them.
pub(super) fn moved() -> Vec<MovedParent> {
    vec![MovedParent {
        space_id: SpaceId::from("space-1"),
        parent_id: SpaceId::from("space-0"),
    }]
}
