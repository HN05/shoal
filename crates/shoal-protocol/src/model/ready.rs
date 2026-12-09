use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReviewMark {
    pub kind: Option<crate::forge::items::link::ItemKind>,
    pub url: Option<crate::forge::items::reference::ItemRef>,
    pub created_at: crate::time::UnixTime,
    /// Never stored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadyMarks {
    pub marks: Vec<ReviewMark>,
    pub skipped: Vec<SkippedPr>,
}

/// The daemon sends the reply as a list so that it pages like every other
/// list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReadyOutcome {
    Marked(ReviewMark),
    Skipped(SkippedPr),
}

impl From<ReadyMarks> for Vec<ReadyOutcome> {
    fn from(ready: ReadyMarks) -> Self {
        let marked = ready.marks.into_iter().map(ReadyOutcome::Marked);
        marked
            .chain(ready.skipped.into_iter().map(ReadyOutcome::Skipped))
            .collect()
    }
}

impl From<Vec<ReadyOutcome>> for ReadyMarks {
    fn from(outcomes: Vec<ReadyOutcome>) -> Self {
        let mut ready = Self::default();
        for outcome in outcomes {
            match outcome {
                ReadyOutcome::Marked(mark) => ready.marks.push(mark),
                ReadyOutcome::Skipped(skipped) => ready.skipped.push(skipped),
            }
        }
        ready
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkippedPr {
    pub url: crate::forge::items::reference::ItemRef,
    pub reason: String,
}
