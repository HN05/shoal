use shoal_protocol::hub::worktrees::{WorktreeNumbering, WorktreesReport};
use shoal_store::{State, Write, watches::Interest};

use crate::daemon::{RenumberedWorktree, WorktreeRecords};

pub(super) struct NoWorktrees;

impl WorktreeRecords for NoWorktrees {
    fn report(&self, _: &State) -> WorktreesReport {
        WorktreesReport::default()
    }

    fn interests(&self) -> Vec<Interest> {
        Vec::new()
    }

    fn take_numbers(&self, _: &Write<'_>, _: &WorktreeNumbering) -> Vec<RenumberedWorktree> {
        Vec::new()
    }

    fn forget_numbers(&self, _: &Write<'_>) {}
}
