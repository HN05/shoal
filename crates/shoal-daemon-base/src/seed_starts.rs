/// When a new worktree takes its repository's seed snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedStart {
    /// Once a pending seed build that brings build inputs no snapshot has
    /// ends.
    AfterPendingBuild,
    /// At once, from the best snapshot there is.
    AtOnce,
}
