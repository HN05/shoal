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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Progress {
    pub status: Option<String>,
    pub steps: Vec<Step>,
    pub current: Option<StepNumber>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<RecordedBlocker>,
    pub updated_at: UnixTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptProgress {
    pub status: Option<String>,
    pub steps: Vec<PlanStep>,
    pub blockers: Vec<PlanBlocker>,
    #[serde(default, skip_serializing_if = "IssueWaits::is_empty")]
    pub issue_waits: IssueWaits,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub ignored_dependencies: std::collections::BTreeSet<String>,
    pub updated_at: UnixTime,
}

pub type IssueWaits = std::collections::BTreeMap<String, Vec<(BlockerKind, String)>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlanBlocker {
    pub blocker: RecordedBlocker,
    pub step: Option<StepRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StepRef {
    Key(String),
    Name(String),
}

impl StepRef {
    pub fn of(step: &PlanStep) -> Self {
        match &step.key {
            Some(key) => Self::Key(key.clone()),
            None => Self::Name(step.name.clone()),
        }
    }

    pub fn names(&self, step: &PlanStep) -> bool {
        *self == Self::of(step)
    }
}

impl Progress {
    pub fn done(&self) -> usize {
        self.steps.iter().filter(|step| step.done).count()
    }

    pub fn blocked(&self) -> bool {
        let mut open = self.steps.iter().filter(|step| !step.done).peekable();
        !self.blockers.is_empty()
            || (open.peek().is_some() && open.all(|step| !step.blockers.is_empty()))
    }

    pub fn all_blockers(&self) -> impl Iterator<Item = (Option<&Step>, &RecordedBlocker)> {
        let space = self.blockers.iter().map(|blocker| (None, blocker));
        let steps = (self.steps.iter()).flat_map(|step| {
            step.blockers
                .iter()
                .map(move |blocker| (Some(step), blocker))
        });
        space.chain(steps)
    }

    pub fn current_step(&self) -> Option<&Step> {
        self.step(self.current?)
    }

    pub fn step(&self, number: StepNumber) -> Option<&Step> {
        number.of(&self.steps)
    }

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
    pub fn at(position: usize) -> Self {
        Self(NonZeroUsize::MIN.saturating_add(position))
    }

    pub fn position(self) -> usize {
        self.0.get() - 1
    }

    pub fn of<T>(self, steps: &[T]) -> Option<&T> {
        steps.get(self.position())
    }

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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<RecordedBlocker>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RecordedBlocker {
    pub kind: BlockerKind,
    pub target: String,
    pub name: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lookup_failed: Option<String>,
}

pub fn removed_blocker(dependent: &crate::space_names::SpaceSelector, target: &str) -> String {
    format!(
        "removed before completion. Release with shoal set {dependent} --remove-blocker {target}"
    )
}

impl RecordedBlocker {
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
    StepState {
        Pending => "pending",
        Active => "active",
        Done => "done",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlanStep {
    pub name: String,
    pub state: StepState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", try_from = "BlockerFields")]
pub enum Blocker {
    Space(String),
    Issue(ItemInput),
    Pr(ItemRef),
    CiRun(ItemRef),
}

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

impl Blocker {
    pub fn kind(&self) -> BlockerKind {
        match self {
            Blocker::Space(_) => BlockerKind::Space,
            Blocker::Issue(_) => BlockerKind::Issue,
            Blocker::Pr(_) => BlockerKind::Pr,
            Blocker::CiRun(_) => BlockerKind::CiRun,
        }
    }
}

impl From<ItemRef> for Blocker {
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
            Err(Refusal::Malformed(_)) => Self::Blocker(Blocker::Space(input.to_owned())),
            Err(refusal) => return Err(refusal.into()),
        })
    }
}

impl NamedBlocker {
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

/// The form [`NamedBlocker::parse`] reads back: a space as named, an item
/// by its URL, and an issue of the blocked work's repository by its
/// selector.
impl std::fmt::Display for Blocker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Space(space) => f.write_str(space),
            Self::Issue(ItemInput::Url(url)) | Self::Pr(url) | Self::CiRun(url) => url.fmt(f),
            Self::Issue(ItemInput::Number(number)) => {
                let item = shoal_selectors::RepositoryItem {
                    repository: None,
                    number: *number,
                };
                shoal_selectors::Selector::Issue(item).fmt(f)
            }
        }
    }
}

impl std::str::FromStr for Blocker {
    type Err = anyhow::Error;

    fn from_str(input: &str) -> Result<Self> {
        match NamedBlocker::parse(input)? {
            NamedBlocker::Blocker(blocker) => Ok(blocker),
            NamedBlocker::Resolve(selector) => {
                anyhow::bail!("{selector} names its blocker by number; name it by its URL")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProgressChange {
    Status(Option<String>),
    Steps(Vec<PlanStep>),
    /// A step a plan tool created on its own; one whose key the plan
    /// already has starts a new plan, as a new task list numbers its tasks
    /// from the start again.
    StepCreated(PlanStep),
    StepChanged {
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<StepState>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        removed: bool,
    },
    AddBlocker {
        blocker: Blocker,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<StepNumber>,
        reason: String,
    },
    RemoveBlocker {
        blocker: Blocker,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<StepNumber>,
    },
}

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
