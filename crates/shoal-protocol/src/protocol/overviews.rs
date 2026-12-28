use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_selectors::{Section, Selector};

use super::{Forwarding, Lifetime, Target};
use crate::change_log::Sequence;
use crate::sections::Services;
use crate::space_names::SpaceSelector;
use shoal_ids::space_ids::SpaceId;

/// Reads of what `view` shows. An issue, PR or CI run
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
    /// What `paths` name of each entity on the page `page` of those they
    /// reach. Answers with [`super::Body::ViewRows`].
    ViewRows {
        paths: Vec<shoal_selectors::Path>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository: Option<crate::repository::Selector>,
        #[serde(default)]
        layout: crate::view_rows::Layout,
        #[serde(default)]
        page: crate::entities::Page,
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
    /// The fields and sections of the space `space`, which this machine
    /// runs, for another machine's overview of it. Answers with
    /// [`super::Body::SpaceSections`], and refuses a space the caller may
    /// not read or this machine no longer runs.
    ReadSpaceSections { space: SpaceId },
    /// The section `section` of the space `space`, which this machine runs,
    /// for another machine's read of it, paged as [`Self::ViewSection`].
    /// Answers with [`super::Body::Section`].
    ReadSpaceSection {
        space: SpaceId,
        section: Section,
        /// The entry the read may narrow to, though the answer may hold more.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entry: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        #[serde(default, skip_serializing_if = "Services::is_listed")]
        services: Services,
    },
    /// What the spaces of this machine that the caller reads hold, of the
    /// kind `only` or of every kind, for another machine's read of it.
    /// Answers with [`super::Body::Section`].
    ReadMachineLeases {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only: Option<shoal_selectors::LeaseKind>,
        #[serde(default, skip_serializing_if = "Services::is_listed")]
        services: Services,
    },
    /// Wait for a commit other than `after`, the last one the caller read
    /// from, any of which may change what a view shows; without it, answer
    /// at once. Answers with the last commit as [`super::Body::Commit`].
    AwaitCommit {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<Sequence>,
    },
}

impl OverviewMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::AwaitCommit { .. } => Lifetime::Resumed,
            Self::ViewRows { .. }
            | Self::ViewOverview { .. }
            | Self::ViewSection { .. }
            | Self::ViewLabels { .. }
            | Self::ReadSpaceSections { .. }
            | Self::ReadSpaceSection { .. }
            | Self::ReadMachineLeases { .. } => Lifetime::Reply,
        }
    }

    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ViewRows { .. }
            | Self::ViewOverview { .. }
            | Self::ViewSection { .. }
            | Self::ViewLabels { .. }
            | Self::ReadSpaceSections { .. }
            | Self::ReadSpaceSection { .. }
            | Self::ReadMachineLeases { .. }
            | Self::AwaitCommit { .. } => true,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::ViewRows { .. }
            | Self::ViewOverview { .. }
            | Self::ViewSection { .. }
            | Self::ViewLabels { .. }
            | Self::ReadSpaceSections { .. }
            | Self::ReadSpaceSection { .. }
            | Self::ReadMachineLeases { .. }
            | Self::AwaitCommit { .. } => true,
        }
    }

    /// The caller's machine answers a view, asking the machine that runs
    /// a space for its sections, which go only there.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::ViewRows { .. }
            | Self::ViewOverview { .. }
            | Self::ViewSection { .. }
            | Self::ViewLabels { .. }
            | Self::AwaitCommit { .. } => Forwarding::Never,
            Self::ReadSpaceSections { .. }
            | Self::ReadSpaceSection { .. }
            | Self::ReadMachineLeases { .. } => Forwarding::Online,
        }
    }

    /// A space's section reads check the caller's access as its status
    /// read does.
    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::ViewRows { .. }
            | Self::ViewOverview { .. }
            | Self::ViewSection { .. }
            | Self::ViewLabels { .. }
            | Self::ReadSpaceSections { .. }
            | Self::ReadSpaceSection { .. }
            | Self::ReadMachineLeases { .. }
            | Self::AwaitCommit { .. } => None,
        }
    }
}
