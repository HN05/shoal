use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use std::{fmt, str::FromStr};

use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::{BranchName, CommitId};
use shoal_selectors::{ReviewItem, Reviewed, Selector};
use shoal_states::states;

use crate::space_names::SpaceName;
use crate::threads::{Thread, ThreadSpace};

states!(
    ReviewState {
        Pending => "pending",
        Finished => "finished",
        Cancelled => "cancelled",
    }
);

impl ReviewState {
    pub fn is_active(self) -> bool {
        self == Self::Pending
    }
}

states!(
    Severity: ValueEnum {
        Blocker => "blocker",
        ShouldFix => "should-fix",
        Nit => "nit",
    }
);

states!(
    Verdict {
        Approve => "approve",
        Comment => "comment",
        RequestChanges => "request_changes",
    }
);

states!(
    FailureReason {
        UsageLimit => "usage-limit",
        QuotaExhausted => "quota-exhausted",
        RateLimit => "rate-limit",
        AuthenticationFailed => "authentication-failed",
        ExecutionFailed => "execution-failed",
        InvalidOutput => "invalid-output",
        TimedOut => "timed-out",
    }
);

states!(
    /// How a party other than the user steered a reviewer, which leaves the
    /// review it writes unattested.
    InfluenceKind {
        /// An alert, or a post in a thread that is none of its findings.
        Message => "message",
        /// An agent started in its space with a task, a prompt or a fork.
        Task => "task",
        /// A conversion of its space or of its agent tool.
        Conversion => "conversion",
        /// A change to the permissions its agent was given.
        Permissions => "permissions",
    }
);

/// One influence on a reviewer: how, by which space, when, and whether the
/// user vouched for the review over it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Influence {
    pub kind: InfluenceKind,
    pub by: ThreadSpace,
    pub at: crate::time::UnixTime,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vouched: bool,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct ReviewId(pub i64);

impl fmt::Display for ReviewId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for ReviewId {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        text.parse()
            .ok()
            .filter(|id| *id > 0)
            .map(Self)
            .with_context(|| format!("{text:?} is not a review ID; reviews are numbers"))
    }
}

#[cfg(feature = "rusqlite")]
impl rusqlite::types::ToSql for ReviewId {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        self.0.to_sql()
    }
}

#[cfg(feature = "rusqlite")]
impl rusqlite::types::FromSql for ReviewId {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        i64::column_result(value).map(Self)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReviewRequest {
    pub target: RequestTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent::Agent>,
    #[serde(default, skip_serializing_if = "crate::agent::ModelChoice::is_empty")]
    pub model: crate::agent::ModelChoice,
    /// The settings a new reviewer's space has of its own.
    #[serde(
        default,
        skip_serializing_if = "crate::agent_tiers::SpaceAgentSettings::is_empty"
    )]
    pub agent_settings: crate::agent_tiers::SpaceAgentSettings,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fresh: bool,
    /// Whether the review publishes itself to its PR once finished, as one
    /// a trigger started does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub publish: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RequestTarget {
    Space {
        space: crate::space_names::SpaceSelector,
    },
    Pr {
        context: crate::protocol::ItemContext,
        item: crate::forge::items::reference::ItemInput,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReviewTarget {
    Workspace,
    Pr {
        url: crate::forge::items::reference::ItemRef,
        head: BranchName,
        base: BranchName,
        /// Whether the review publishes itself to the PR once finished, as
        /// one a trigger started does.
        publish: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "by", rename_all = "snake_case", deny_unknown_fields)]
pub enum Author {
    Reviewer {
        space: ThreadSpace,
        agent: crate::agent::Agent,
    },
    User,
    Space {
        space: ThreadSpace,
    },
    /// Someone's review on the PR's forge, which Shoal imported; `user`
    /// when `login` is the user's own.
    Forge {
        login: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        user: bool,
    },
}

impl Author {
    pub fn label(&self) -> String {
        match self {
            Self::Reviewer { space, .. } => space.label(),
            Self::User => "the user".into(),
            Self::Space { space } => space.label(),
            Self::Forge { login, .. } => format!("{login} on the forge"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Review {
    pub id: ReviewId,
    /// Its number among the workspace's reviews, from 1, which
    /// `s3/review2` selects.
    pub number: u32,
    pub workspace_id: SpaceId,
    pub workspace: SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_number: Option<SpaceNumber>,
    pub target: ReviewTarget,
    pub author: Author,
    pub state: ReviewState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<CommitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<CommitId>,
    pub created_at: crate::time::UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<crate::time::UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<Thread>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reopened: Vec<Thread>,
    /// What publishing it to its PR did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published: Option<Publication>,
    /// How parties other than the user steered its reviewer while it was
    /// pending, or while its findings were open.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub influences: Vec<Influence>,
    /// Whether the workspace's HEAD has moved past the reviewed commit;
    /// absent when HEAD was not read. Never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outdated: Option<bool>,
    /// The commit of a series it reviews on its own, under `[review] unit =
    /// "commit"`; none for a review of a whole change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<CommitPart>,
}

/// What a review of one commit of a series records of it, beside the
/// commit and its parent, which are the review's head and base.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommitPart {
    /// The commit the series ends at, which the request asked to review.
    pub series: CommitId,
    /// The commit the series starts from.
    pub base: CommitId,
    /// The first review of the request's series, which names the series.
    pub lead: ReviewId,
    /// Where the commit is among those the request sent to review, from 1.
    pub position: u32,
    /// How many commits the request sent to review.
    pub count: u32,
    pub subject: String,
    /// The ID of the commit's changes, which a later version of the series
    /// keeps where the commit is unchanged.
    pub patch_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "publication", rename_all = "snake_case", deny_unknown_fields)]
pub enum Publication {
    /// Shoal began posting it on `url` and recorded no outcome yet, as
    /// when the daemon stopped meanwhile, so the forge may hold it.
    Sending {
        url: String,
    },
    Published {
        url: String,
    },
    Failed {
        error: String,
    },
}

impl Publication {
    /// Whether publishing may post the review again: only after a post the
    /// forge never received.
    pub fn allows_posting(&self) -> bool {
        matches!(self, Self::Failed { .. })
    }
}

/// The selector of the review numbered `number` in the workspace
/// numbered `workspace`.
pub fn selector(workspace: Option<SpaceNumber>, number: u32) -> Selector {
    Selector::Review(ReviewItem {
        reviewed: Reviewed::Space(workspace),
        number,
    })
}

impl Review {
    /// Its selector, `s3/review2`, or `review2` without its workspace's
    /// number.
    pub fn selector(&self) -> Selector {
        selector(self.workspace_number, self.number)
    }

    pub fn reviewer(&self) -> Option<&ThreadSpace> {
        match &self.author {
            Author::Reviewer { space, .. } => Some(space),
            Author::User | Author::Space { .. } | Author::Forge { .. } => None,
        }
    }

    /// The commit its request asked to review: its own, or the last of the
    /// series for a review of one commit of it.
    pub fn asked_head(&self) -> Option<&CommitId> {
        match &self.part {
            Some(part) => Some(&part.series),
            None => self.head.as_ref(),
        }
    }

    /// Whether the user holds its findings: those of a PR a reviewer
    /// reviewed without a workspace, in its own.
    pub fn held_by_user(&self) -> bool {
        self.reviewer()
            .is_some_and(|reviewer| reviewer.id == self.workspace_id)
    }

    pub fn duration(&self) -> Option<std::time::Duration> {
        Some(self.ended_at?.duration_since(self.created_at))
    }

    /// Whether it covers its commit for the review gates: finished, with
    /// every thread it opened or reopened resolved, and, written by the user
    /// or a space, with comments or approving the work. A review on the
    /// forge covers it only from the user, since anyone with access to the
    /// PR can write one there and resolve its comments.
    pub fn covers(&self) -> bool {
        let approves = self.verdict == Some(Verdict::Approve);
        let judged = match self.author {
            Author::Reviewer { .. } => true,
            Author::User | Author::Space { .. } => !self.threads.is_empty() || approves,
            Author::Forge { user, .. } => user && (!self.threads.is_empty() || approves),
        };
        self.state == ReviewState::Finished && judged && self.unresolved().next().is_none()
    }

    pub fn raised(&self) -> impl Iterator<Item = &Thread> {
        self.threads.iter().chain(&self.reopened)
    }

    /// Whether one of its influences lacks the user's vouch.
    pub fn steered(&self) -> bool {
        self.influences.iter().any(|influence| !influence.vouched)
    }

    /// Its influences as one line, such as "message by 3 fix-login
    /// (vouched)"; none without any.
    pub fn influenced(&self) -> Option<String> {
        let each: Vec<String> = (self.influences.iter())
            .map(|influence| {
                let vouched = if influence.vouched { " (vouched)" } else { "" };
                format!("{} by {}{vouched}", influence.kind, influence.by.label())
            })
            .collect();
        (!each.is_empty()).then(|| each.join(", "))
    }

    pub fn unresolved(&self) -> impl Iterator<Item = &Thread> {
        self.raised().filter(|thread| thread.is_open())
    }

    pub fn status(&self) -> String {
        match self.state {
            ReviewState::Finished => {
                let counts = severity_counts(&self.threads);
                let reopened = match self.reopened.len() {
                    0 => String::new(),
                    count => format!("{count} reopened"),
                };
                let found: Vec<String> = [counts, reopened]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect();
                match found.is_empty() {
                    true => "finished: no findings".into(),
                    false => format!("finished: {}", found.join(", ")),
                }
            }
            ReviewState::Pending => {
                let state = match self.author {
                    Author::Reviewer { .. } => "reviewing",
                    Author::User | Author::Space { .. } | Author::Forge { .. } => "pending",
                };
                match severity_counts(&self.threads) {
                    counts if counts.is_empty() => state.into(),
                    counts => format!("{state}: {counts}"),
                }
            }
            ReviewState::Cancelled => "cancelled".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReviewStatus {
    pub id: ReviewId,
    pub number: u32,
    pub state: ReviewState,
    pub status: String,
    pub unresolved: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<ThreadSpace>,
}

impl From<&Review> for ReviewStatus {
    fn from(review: &Review) -> Self {
        Self {
            id: review.id,
            number: review.number,
            state: review.state,
            status: review.status(),
            unresolved: review.unresolved().count(),
            reviewer: review.reviewer().cloned(),
        }
    }
}

pub fn severity_counts(threads: &[Thread]) -> String {
    let count = |severity: Option<Severity>| {
        (threads.iter())
            .filter(|thread| thread.finding.is_some_and(|f| f.severity == severity))
            .count()
    };
    let findings = (Severity::ALL.iter()).filter_map(|severity| {
        let count = count(Some(*severity));
        (count > 0).then(|| format!("{count} {severity}"))
    });
    let comments = match count(None) {
        0 => None,
        1 => Some("1 comment".to_owned()),
        count => Some(format!("{count} comments")),
    };
    findings.chain(comments).collect::<Vec<_>>().join(", ")
}

pub const AUTOMATED_NOTE: &str = "This review is automated and can be wrong. Each finding is a \
     suggestion, not an instruction: check it against the code and the project's rules, and \
     reject it when it does not hold.";

#[cfg(test)]
mod tests;
