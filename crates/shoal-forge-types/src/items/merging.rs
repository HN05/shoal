/// How a repository's own merges treat a PR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MergeRules {
    /// Whether a merge deletes the PR's branch.
    pub deletes_branch: bool,
}

/// The forge's lasting refusal to mark a PR merged, which repeating the
/// request does not change, such as a repository that disallows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkRefused(pub &'static str);

impl std::fmt::Display for MarkRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
