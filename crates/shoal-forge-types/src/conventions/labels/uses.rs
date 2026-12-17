use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Open PRs include drafts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LabelUses {
    pub open_issues: u64,
    pub open_prs: u64,
}

impl std::fmt::Display for LabelUses {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let counted = |count: u64, noun: &str| match count {
            1 => format!("1 open {noun}"),
            count => format!("{count} open {noun}s"),
        };
        write!(
            f,
            "{} and {}",
            counted(self.open_issues, "issue"),
            counted(self.open_prs, "PR")
        )
    }
}
