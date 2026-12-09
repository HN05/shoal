use serde::{Deserialize, Serialize};

/// A kind of entity a selector names, each with its one prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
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
}

impl Kind {
    /// Every kind, in the order a refusal lists them.
    pub const ALL: [Self; 9] = [
        Self::Space,
        Self::Machine,
        Self::Repository,
        Self::Alert,
        Self::Issue,
        Self::Pr,
        Self::Ci,
        Self::Thread,
        Self::Approval,
    ];

    /// The letters that start its selectors.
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
        }
    }

    /// What people call an entity of the kind.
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
        }
    }

    /// The kind that numbers it, which a selector names before a `/`; none
    /// for a kind numbered across the hub.
    pub const fn owner(self) -> Option<Self> {
        match self {
            Self::Issue | Self::Pr | Self::Ci => Some(Self::Repository),
            Self::Thread | Self::Approval => Some(Self::Space),
            Self::Space | Self::Machine | Self::Repository | Self::Alert => None,
        }
    }

    /// The digits of the number `text` selects an entity of this kind by,
    /// where a position takes only this kind: its selector, or its digits
    /// alone. Such text never names one by a name.
    pub fn digits(self, text: &str) -> Option<&str> {
        let digits = text.strip_prefix(self.prefix()).unwrap_or(text);
        let all_digits = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
        all_digits.then_some(digits)
    }

    /// The kind whose prefix is `letters`.
    pub fn of_prefix(letters: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.prefix() == letters)
    }

    /// The kind whose name `letters` spells out instead of its prefix, such
    /// as `space`, which a refusal answers with the prefix.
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
