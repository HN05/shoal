use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_selectors::{Section, Selector};

use super::{Forwarding, Target};
use crate::space_names::SpaceSelector;

/// Reads of what `view` shows of one entity. An issue, PR or CI run
/// without its repository is in the registered repository `repository`
/// names, as `r12/pr42` names one. Another item without its owner takes
/// the one of the space `space`, as `resolve` does.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OverviewMethod {
    ViewLabels {
        query: crate::labels::Query,
        space: Option<SpaceSelector>,
        directory: Option<std::path::PathBuf>,
    },
    /// The overview of the entity `selector` names. Answers with
    /// [`super::Body::Overview`].
    ViewOverview {
        selector: Selector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository: Option<crate::repository::Selector>,
    },
    /// The section `section` of the entity `selector` names: at most
    /// `limit` entries of a log, or files of a diff, those of a diff after
    /// the path `after`, or only its entry `entry`. Answers with
    /// [`super::Body::Section`].
    ViewSection {
        selector: Selector,
        section: Section,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entry: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository: Option<crate::repository::Selector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
    },
}

impl OverviewMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ViewOverview { .. } | Self::ViewSection { .. } | Self::ViewLabels { .. } => true,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::ViewOverview { .. } | Self::ViewSection { .. } | Self::ViewLabels { .. } => true,
        }
    }

    /// This machine reads the sections of its own spaces only, until
    /// another machine's records are replicated here.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::ViewOverview { .. } | Self::ViewSection { .. } | Self::ViewLabels { .. } => {
                Forwarding::Never
            }
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::ViewOverview { .. } | Self::ViewSection { .. } | Self::ViewLabels { .. } => None,
        }
    }
}
