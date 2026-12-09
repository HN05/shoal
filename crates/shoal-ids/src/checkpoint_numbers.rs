crate::macros::number!(
    /// A checkpoint's number among its workspace's checkpoints, counted
    /// from 1.
    CheckpointNumber(u64)
);

crate::macros::digits_display!(CheckpointNumber);
