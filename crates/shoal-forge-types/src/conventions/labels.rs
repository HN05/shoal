pub mod change;
pub mod deletion;
pub mod history;
pub mod uses;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::numbers::LabelId;
use uses::LabelUses;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Label {
    pub name: String,
    pub description: String,
    /// `#rrggbb`, or empty where the forge gives no color.
    pub color: String,
    pub exclusive: bool,
    pub source: LabelSource,
}

impl Label {
    /// The label on one line: its name, then its color and exclusivity,
    /// then its description.
    pub fn described(&self) -> String {
        let exclusive = if self.exclusive { ", exclusive" } else { "" };
        let description = match self.description.as_str() {
            "" => String::new(),
            description => format!(": {description}"),
        };
        format!("{} ({}{exclusive}){description}", self.name, self.color)
    }
}

shoal_states::states!(LabelSource {
    Repository => "repository",
    /// From the organization or group that owns the repository.
    Inherited => "inherited",
});

/// A label with the ID the forge gave it, so a later request can tell a
/// changed or replaced label from the one it read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Identified {
    pub id: LabelId,
    pub label: Label,
}

/// A label request the forge was never sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LabelRefusal {
    BlankName,
    Missing {
        name: String,
    },
    Ambiguous {
        name: String,
        matches: Vec<String>,
    },
    Inherited {
        name: String,
    },
    Taken {
        name: String,
        existing: String,
    },
    Unchanged {
        name: String,
    },
    Changed {
        name: String,
    },
    PlanOutdated {
        name: String,
    },
    UsesChanged {
        name: String,
        planned: LabelUses,
        current: LabelUses,
    },
    Uncounted {
        name: String,
        reason: &'static str,
    },
}

impl std::fmt::Display for LabelRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BlankName => write!(f, "a label name cannot be empty"),
            Self::Missing { name } => write!(
                f,
                "the repository has no label {name}; shoal label ls lists its labels"
            ),
            Self::Ambiguous { name, matches } => write!(
                f,
                "label {name} matches several of the repository's labels ({}); rename or delete all but one on the forge first",
                matches.join(", ")
            ),
            Self::Inherited { name } => write!(
                f,
                "label {name} belongs to the organization or group that owns the repository, and Shoal changes only the repository's own labels"
            ),
            Self::Taken { name, existing } => write!(
                f,
                "the repository already takes a label named {existing}, so it cannot gain one named {name}"
            ),
            Self::Unchanged { name } => write!(
                f,
                "the edit of label {name} changes nothing; give a new name, color, description or exclusivity"
            ),
            Self::Changed { name } => write!(
                f,
                "label {name} changed after Shoal read it, so Shoal left it as it is; read it again and retry"
            ),
            Self::PlanOutdated { name } => write!(
                f,
                "label {name} changed, went or was replaced after Shoal planned its deletion"
            ),
            Self::UsesChanged {
                name,
                planned,
                current,
            } => write!(
                f,
                "label {name} was on {planned} when Shoal planned its deletion and is on {current} now"
            ),
            Self::Uncounted { name, reason } => write!(
                f,
                "Shoal cannot count the open issues and PRs with label {name}: {reason}"
            ),
        }
    }
}

impl std::error::Error for LabelRefusal {}

/// The labels a request for `name` means. Names match exactly, or ignoring
/// case on forges that treat names alike regardless of case.
pub fn matching<'a>(labels: &'a [Identified], name: &str, fold_case: bool) -> Vec<&'a Identified> {
    let exact: Vec<_> = labels
        .iter()
        .filter(|found| found.label.name == name)
        .collect();
    if !exact.is_empty() || !fold_case {
        return exact;
    }
    labels
        .iter()
        .filter(|found| found.label.name.to_lowercase() == name.to_lowercase())
        .collect()
}

/// The repository's own label that a change of `name` targets.
pub fn target(
    labels: &[Identified],
    name: &str,
    fold_case: bool,
) -> Result<Identified, LabelRefusal> {
    let matches = matching(labels, name, fold_case);
    let own: Vec<_> = matches
        .iter()
        .filter(|found| found.label.source == LabelSource::Repository)
        .collect();
    match (own.as_slice(), matches.is_empty()) {
        ([found], _) => Ok((**found).clone()),
        ([], true) => Err(LabelRefusal::Missing { name: name.into() }),
        ([], false) => Err(LabelRefusal::Inherited { name: name.into() }),
        (several, _) => Err(LabelRefusal::Ambiguous {
            name: name.into(),
            matches: several
                .iter()
                .map(|found| format!("ID {}", found.id))
                .collect(),
        }),
    }
}

/// Refuses a change of `expected` unless the forge still lists that label,
/// under the same ID, with the same fields.
pub fn check_unchanged(labels: &[Identified], expected: &Identified) -> Result<(), LabelRefusal> {
    match labels.iter().any(|found| found == expected) {
        true => Ok(()),
        false => Err(LabelRefusal::Changed {
            name: expected.label.name.clone(),
        }),
    }
}

/// Refuses `name` for a new or renamed label while another label the
/// repository's items can take, its own or an inherited one, holds it.
pub fn check_free(
    labels: &[Identified],
    name: &str,
    fold_case: bool,
    renamed: Option<LabelId>,
) -> Result<(), LabelRefusal> {
    let taken = matching(labels, name, fold_case)
        .into_iter()
        .find(|found| Some(found.id) != renamed);
    match taken {
        Some(found) => Err(LabelRefusal::Taken {
            name: name.into(),
            existing: found.label.name.clone(),
        }),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests;
