#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedStart {
    AfterPendingBuild,
    AtOnce,
}
