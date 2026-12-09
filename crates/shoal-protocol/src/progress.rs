//! A space's progress: its status line, its plan's steps and what blocks
//! the space or a step.
use std::num::NonZeroUsize;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use crate::{
    forge::items::{
        link::LinkKind,
        reference::{ItemInput, ItemRef},
    },
    state::BlockerKind,
    time::UnixTime,
};

/// The most steps a plan keeps; a longer one keeps its first.
pub const MAX_STEPS: usize = 50;

/// A space's progress as its agent last reported it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Progress {
    /// One line in the agent's words; none until it sets one.
    pub status: Option<String>,
    pub steps: Vec<Step>,
    /// The number of the step under way: the one the agent's plan tool marks
    /// in progress, else the first not done; none once every step is done.
    pub current: Option<StepNumber>,
    /// What blocks the whole space.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<RecordedBlocker>,
    /// When it last changed.
    pub updated_at: UnixTime,
}

impl Progress {
    /// How many steps are done.
    pub fn done(&self) -> usize {
        self.steps.iter().filter(|step| step.done).count()
    }

    /// Whether the space is blocked: something blocks it, or every step
    /// that is not done.
    pub fn blocked(&self) -> bool {
        let mut open = self.steps.iter().filter(|step| !step.done).peekable();
        !self.blockers.is_empty()
            || (open.peek().is_some() && open.all(|step| !step.blockers.is_empty()))
    }

    /// Every blocker, the space's first, each with the step it blocks.
    pub fn all_blockers(&self) -> impl Iterator<Item = (Option<&Step>, &RecordedBlocker)> {
        let space = self.blockers.iter().map(|blocker| (None, blocker));
        let steps = (self.steps.iter()).flat_map(|step| {
            step.blockers
                .iter()
                .map(move |blocker| (Some(step), blocker))
        });
        space.chain(steps)
    }

    /// The step under way.
    pub fn current_step(&self) -> Option<&Step> {
        self.step(self.current?)
    }

    /// The step numbered `number`.
    pub fn step(&self, number: StepNumber) -> Option<&Step> {
        number.of(&self.steps)
    }

    /// Each step with its number.
    pub fn numbered_steps(&self) -> impl Iterator<Item = (StepNumber, &Step)> {
        StepNumber::numbered(&self.steps)
    }
}

/// A step's number in its plan, counted from 1 as `shoal progress` shows
/// the steps.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct StepNumber(NonZeroUsize);

impl StepNumber {
    /// The number of the step at `position` of its plan's steps.
    pub fn at(position: usize) -> Self {
        Self(NonZeroUsize::MIN.saturating_add(position))
    }

    /// Where the step it numbers lies in its plan's steps.
    pub fn position(self) -> usize {
        self.0.get() - 1
    }

    /// The step it numbers among `steps`.
    pub fn of<T>(self, steps: &[T]) -> Option<&T> {
        steps.get(self.position())
    }

    /// Each of `steps` with its number.
    pub fn numbered<T>(steps: &[T]) -> impl Iterator<Item = (Self, &T)> {
        (steps.iter().enumerate()).map(|(position, step)| (Self::at(position), step))
    }
}

impl std::fmt::Display for StepNumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, f)
    }
}

impl std::str::FromStr for StepNumber {
    type Err = anyhow::Error;

    fn from_str(input: &str) -> Result<Self> {
        use anyhow::Context as _;
        let number: usize = input.parse().context("a step number is a whole number")?;
        let number = NonZeroUsize::new(number).context("steps are numbered from 1")?;
        Ok(Self(number))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Step {
    pub name: String,
    pub done: bool,
    /// What blocks this step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<RecordedBlocker>,
}

/// What blocks a space or one of its steps, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RecordedBlocker {
    pub kind: BlockerKind,
    /// The space's ID, or the issue's, PR's or CI run's URL.
    pub target: String,
    /// The space's name, or the URL.
    pub name: String,
    /// One line on why it blocks.
    pub reason: String,
    /// Why the last lookup of it failed, which keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lookup_failed: Option<String>,
    /// Where an issue, PR, space or CI run blocker is recorded; none for
    /// another kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded: Option<Recording>,
}

/// Where a blocker is recorded besides Shoal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Recording {
    /// A "blocked by" dependency of the space's assigned issue `issue`.
    Dependency {
        issue: ItemRef,
        state: DependencyState,
    },
    /// A line of the "Blocked by" section Shoal keeps in the body of the
    /// space's assigned issue `issue`, for a blocker no dependency records.
    Section { issue: ItemRef, state: SectionState },
    /// In Shoal only, for `reason`.
    ShoalOnly { reason: ShoalOnly },
}

states!(
    /// Where Shoal's part in a blocker's dependency stands.
    DependencyState {
        /// Shoal is yet to write it, and tries again until the forge answers.
        Writing => "writing",
        /// Shoal wrote it, so removing the blocker in Shoal removes it.
        Written => "written",
        /// It existed already, so Shoal leaves it on the forge.
        Existing => "existing",
    }
);

states!(
    /// Where Shoal's part in a blocker's line of a "Blocked by" section
    /// stands.
    SectionState {
        /// Shoal is yet to write it.
        Listing => "listing",
        /// The section showed it, so deleting it there lifts the blocker.
        Listed => "listed",
    }
);

/// Why a blocker stays in Shoal only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShoalOnly {
    /// `[issue] record_blockers` is off.
    Setting,
    /// The space has no assigned issue.
    Unassigned,
    /// The blocker is the assigned issue it would hold back, which cannot
    /// depend on itself.
    OwnIssue,
}

impl std::fmt::Display for Recording {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Dependency {
                issue,
                state: DependencyState::Writing,
            } => write!(f, "being recorded on #{}", issue.number().get()),
            Self::Dependency { issue, .. } => {
                write!(f, "a dependency of #{}", issue.number().get())
            }
            Self::Section {
                issue,
                state: SectionState::Listing,
            } => write!(f, "being listed in the body of #{}", issue.number().get()),
            Self::Section { issue, .. } => {
                write!(f, "listed in the body of #{}", issue.number().get())
            }
            Self::ShoalOnly { reason } => write!(f, "in Shoal only: {reason}"),
        }
    }
}

impl std::fmt::Display for ShoalOnly {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Setting => f.write_str("[issue] record_blockers is off"),
            Self::Unassigned => f.write_str("the space has no assigned issue"),
            Self::OwnIssue => f.write_str("the blocker is the issue it would hold back"),
        }
    }
}

impl RecordedBlocker {
    /// What it is, as in `issue https://…` or `space api`.
    pub fn cause(&self) -> String {
        let kind = match self.kind {
            BlockerKind::Space | BlockerKind::Launch => "space",
            BlockerKind::Issue => "issue",
            BlockerKind::Pr => "PR",
            BlockerKind::CiRun => "CI run",
            BlockerKind::Setup => "setup of",
        };
        format!("{kind} {}", self.name)
    }
}

states!(
    /// Where a plan step stands.
    StepState {
        Pending => "pending",
        /// Under way, as the agent's plan tool marks it.
        Active => "active",
        Done => "done",
    }
);

/// A step as an agent's plan tool or task list reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlanStep {
    pub name: String,
    pub state: StepState,
    /// The ID the plan tool gave it, by which later changes name it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// What blocks work until it clears. A URL of another kind than the
/// variant's is refused as the blocker is read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", try_from = "BlockerFields")]
pub enum Blocker {
    /// A space, or for a launch a queued launch of the same repository, by
    /// name or ID.
    Space(String),
    /// An issue, by URL, or by number in the space's repository.
    Issue(ItemInput),
    /// A PR, by URL.
    Pr(ItemRef),
    /// A CI run, by URL.
    CiRun(ItemRef),
}

/// How a [`Blocker`] reads, before its URL's kind is checked.
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum BlockerFields {
    Space(String),
    Issue(ItemInput),
    Pr(ItemRef),
    CiRun(ItemRef),
}

impl TryFrom<BlockerFields> for Blocker {
    type Error = anyhow::Error;

    fn try_from(fields: BlockerFields) -> anyhow::Result<Self> {
        let (blocker, url) = match fields {
            BlockerFields::Space(space) => return Ok(Self::Space(space)),
            BlockerFields::Issue(ItemInput::Url(url)) => (
                Self::Issue(ItemInput::Url(url.clone())),
                Some((url, LinkKind::Issue)),
            ),
            BlockerFields::Issue(number) => (Self::Issue(number), None),
            BlockerFields::Pr(url) => (Self::Pr(url.clone()), Some((url, LinkKind::Pr))),
            BlockerFields::CiRun(url) => (Self::CiRun(url.clone()), Some((url, LinkKind::Ci))),
        };
        if let Some((url, kind)) = url {
            url.of_kind(kind)?;
        }
        Ok(blocker)
    }
}

impl From<ItemRef> for Blocker {
    /// The blocker that `item` is, by its kind.
    fn from(item: ItemRef) -> Self {
        match item.kind() {
            LinkKind::Issue => Self::Issue(ItemInput::Url(item)),
            LinkKind::Pr => Self::Pr(item),
            LinkKind::Ci => Self::CiRun(item),
        }
    }
}

/// What a blocker argument names: a blocker, or the selector of a PR, a CI
/// run or another repository's issue, which names one only once it
/// resolves to its URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NamedBlocker {
    Blocker(Blocker),
    Resolve(shoal_selectors::Selector),
}

impl NamedBlocker {
    /// Where a blocker goes, which takes several kinds, so a selector needs
    /// its prefix.
    pub const POSITION: shoal_selectors::Position = shoal_selectors::Position::of(&[
        shoal_selectors::Kind::Space,
        shoal_selectors::Kind::Issue,
        shoal_selectors::Kind::Pr,
        shoal_selectors::Kind::Ci,
    ]);

    /// What `input` names: an issue, PR or CI run by its URL or selector,
    /// a space by its selector, such as `s12`, or a space or queued agent by
    /// its ID. A selector of another kind, or a bare number, is refused.
    pub fn parse(input: &str) -> Result<Self> {
        use shoal_selectors::{Refusal, Selector};
        if crate::forge::IssueInput::parse(input) == crate::forge::IssueInput::Url {
            return Ok(Self::Blocker(input.parse::<ItemRef>()?.into()));
        }
        Ok(match Self::POSITION.parse(input) {
            Ok(Selector::Space(number)) => {
                Self::Blocker(Blocker::Space(Selector::Space(number).to_string()))
            }
            Ok(Selector::Issue(item)) if item.repository.is_none() => {
                Self::Blocker(Blocker::Issue(ItemInput::Number(item.number)))
            }
            Ok(selector) => Self::Resolve(selector),
            // Text that is no selector, such as an ID.
            Err(Refusal::Malformed(_)) => Self::Blocker(Blocker::Space(input.to_owned())),
            Err(refusal) => return Err(refusal.into()),
        })
    }
}

impl NamedBlocker {
    /// The kind and number of an issue, PR or CI run it names by number
    /// alone, which the repository of the space it blocks gives.
    pub fn numbered(&self) -> Option<(LinkKind, u64)> {
        use shoal_selectors::Selector;
        match self {
            Self::Blocker(Blocker::Issue(ItemInput::Number(number))) => {
                Some((LinkKind::Issue, *number))
            }
            Self::Resolve(Selector::Pr(item)) if item.repository.is_none() => {
                Some((LinkKind::Pr, item.number))
            }
            Self::Resolve(Selector::Ci(item)) if item.repository.is_none() => {
                Some((LinkKind::Ci, item.number))
            }
            Self::Blocker(_) | Self::Resolve(_) => None,
        }
    }
}

impl std::str::FromStr for Blocker {
    type Err = anyhow::Error;

    /// The blocker `input` names, which a selector of a PR, a CI run or
    /// another repository's issue does only once it resolves to its URL.
    fn from_str(input: &str) -> Result<Self> {
        match NamedBlocker::parse(input)? {
            NamedBlocker::Blocker(blocker) => Ok(blocker),
            NamedBlocker::Resolve(selector) => {
                anyhow::bail!("{selector} names its blocker by number; name it by its URL")
            }
        }
    }
}

/// A change to a space's progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProgressChange {
    /// The status line; none clears it.
    Status(Option<String>),
    /// Every step, replacing the plan.
    Steps(Vec<PlanStep>),
    /// A step a plan tool created on its own; one whose key the plan
    /// already has starts a new plan, as a new task list numbers its tasks
    /// from the start again.
    StepCreated(PlanStep),
    /// A plan tool changed the step it names by `key`.
    StepChanged {
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<StepState>,
        /// The tool deleted the step.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        removed: bool,
    },
    /// Record that `blocker` blocks the space, or its step numbered `step`,
    /// for `reason`. `issue` names the assigned issue an issue or PR blocker
    /// holds back, which a space with several needs.
    AddBlocker {
        blocker: Blocker,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<StepNumber>,
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        issue: Option<ItemInput>,
    },
    /// Remove `blocker` from the space, or from its step numbered `step`.
    RemoveBlocker {
        blocker: Blocker,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<StepNumber>,
    },
}

/// A status line, step name or blocker reason: a nonempty single line without control
/// characters, as an alert's.
pub fn validate_line(kind: &str, value: &str) -> Result<()> {
    anyhow::ensure!(
        !value.trim().is_empty()
            && value.len() <= crate::validate::MAX_MESSAGE_LEN
            && !value.chars().any(char::is_control),
        "{kind} must be a nonempty single line without control characters (max {} bytes)",
        crate::validate::MAX_MESSAGE_LEN
    );
    Ok(())
}

/// `value` made a valid step name: control characters become spaces and a
/// long one is cut. None when nothing is left.
pub fn step_name(value: &str) -> Option<String> {
    let line: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = line.trim();
    (!line.is_empty())
        .then(|| shoal_text::cut_bytes(line.to_owned(), crate::validate::MAX_MESSAGE_LEN))
}

#[cfg(test)]
mod tests;
