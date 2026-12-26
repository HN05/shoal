/// Whether a mode's new worktrees take their repository's build outputs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BuildOutputs {
    /// From the seed, waiting for a build that brings new build inputs.
    #[default]
    Seeded,
    /// None, since its agents neither build nor run tests: the seed and its
    /// builds never hold the worktree up.
    Unused,
}

impl BuildOutputs {
    pub fn of(builds: bool) -> Self {
        match builds {
            true => Self::Seeded,
            false => Self::Unused,
        }
    }

    pub fn is_seeded(&self) -> bool {
        *self == Self::Seeded
    }
}
