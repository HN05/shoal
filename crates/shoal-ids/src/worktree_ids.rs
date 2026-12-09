crate::macros::text_id!(
    /// The ID of a worktree, a record of its own that spaces reach through
    /// their access to it.
    WorktreeId
);

crate::macros::number!(
    /// The number of a worktree, unique among the worktrees that exist and
    /// freed when one goes.
    WorktreeNumber(u32)
);

crate::macros::digits_display!(WorktreeNumber);
