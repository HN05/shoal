use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Space,
    Machine,
    Repository,
    Alert,
    Issue,
    Pr,
    Ci,
    Thread,
    Approval,
    Post,
    Review,
}

impl Kind {
    pub const ALL: [Self; 11] = [
        Self::Space,
        Self::Machine,
        Self::Repository,
        Self::Alert,
        Self::Issue,
        Self::Pr,
        Self::Ci,
        Self::Thread,
        Self::Approval,
        Self::Post,
        Self::Review,
    ];

    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Space => "s",
            Self::Machine => "m",
            Self::Repository => "r",
            Self::Alert => "a",
            Self::Issue => "i",
            Self::Pr => "pr",
            Self::Ci => "ci",
            Self::Thread => "t",
            Self::Approval => "ap",
            Self::Post => "post",
            Self::Review => "review",
        }
    }

    pub const fn noun(self) -> &'static str {
        match self {
            Self::Space => "space",
            Self::Machine => "machine",
            Self::Repository => "repository",
            Self::Alert => "alert",
            Self::Issue => "issue",
            Self::Pr => "PR",
            Self::Ci => "CI run",
            Self::Thread => "thread",
            Self::Approval => "approval request",
            Self::Post => "post",
            Self::Review => "review",
        }
    }

    pub const fn owner(self) -> Option<Self> {
        match self {
            Self::Issue | Self::Pr | Self::Ci => Some(Self::Repository),
            Self::Thread | Self::Approval => Some(Self::Space),
            Self::Space | Self::Machine | Self::Repository | Self::Alert => None,
            Self::Post | Self::Review => None,
        }
    }

    /// The kinds whose whole selector comes before this kind's number, as
    /// in `s3/t2/post1`; none for a kind an owner's number precedes.
    pub const fn within(self) -> &'static [Self] {
        match self {
            Self::Post => &[Self::Thread, Self::Issue, Self::Pr],
            Self::Review => &[Self::Pr, Self::Space],
            Self::Space | Self::Machine | Self::Repository | Self::Alert => &[],
            Self::Issue | Self::Pr | Self::Ci | Self::Thread | Self::Approval => &[],
        }
    }

    pub fn digits(self, text: &str) -> Option<&str> {
        let digits = text.strip_prefix(self.prefix()).unwrap_or(text);
        let all_digits = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
        all_digits.then_some(digits)
    }

    pub fn of_prefix(letters: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.prefix() == letters)
    }

    pub fn spelt_out(letters: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.long_words().contains(&letters))
    }

    fn long_words(self) -> &'static [&'static str] {
        match self {
            Self::Space => &["space", "workspace", "chat"],
            Self::Machine => &["machine", "member"],
            Self::Repository => &["repo", "repository"],
            Self::Alert => &["alert"],
            Self::Issue => &["issue"],
            Self::Pr => &["p", "pull", "mr"],
            Self::Ci => &["run", "job"],
            Self::Thread => &["thread"],
            Self::Approval => &["approval", "request"],
            Self::Post => &["comment", "reply"],
            Self::Review => &["rev"],
        }
    }
}

impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.noun())
    }
}

#[cfg(test)]
mod tests;
