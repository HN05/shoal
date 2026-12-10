use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Lifetime, Target};
use crate::reviews::ReviewId;
use crate::space_names::SpaceSelector;

/// Requests about local reviews, whose findings are threads. Reviews come
/// back as pieces of their JSON, in as many frames as they need.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReviewMethod {
    /// Wake the target's reviewer for a review of its work at its current
    /// head, or start one, answering with the review it is asked for.
    RequestReview {
        request: crate::reviews::ReviewRequest,
    },
    /// The caller's pending reviews, oldest first, of every machine that
    /// runs a space it sees; forwarded from another machine, those this
    /// machine keeps.
    PendingReviews,
    /// Submit the caller's pending review of the workspace, else its only
    /// one on any machine, at the workspace's HEAD.
    SubmitReview {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        approve: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
    },
    /// Cancel review `id`, else the caller's pending review of the
    /// workspace or its queued or running one; a pending review goes with
    /// its threads.
    CancelReview {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<ReviewId>,
        /// Whether the workspace is the one the command runs in, rather than
        /// one it names: with nothing to cancel there, the caller's only
        /// pending review, on any machine, goes.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        here: bool,
    },
    /// Reviews of the workspaces, newest first: of one workspace, of a
    /// repository's, or of all, in as many frames as they need.
    ListReviews {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository: Option<crate::repository::Selector>,
    },
    ShowReview {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<ReviewId>,
    },
    /// Long-lived: the ID of review `id`, else of the workspace's latest,
    /// once it ends.
    AwaitReview {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<ReviewId>,
    },
    /// Refuse `shoal pr open` of a new PR before it pushes when the
    /// workspace's review gate would hold the caller.
    CheckPrGate { workspace: SpaceSelector },
    /// The user vouches for review `id` over the influences on its
    /// reviewer so far, or withdraws that with `undo`. The daemon fills in
    /// its workspace.
    VouchReview {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace: Option<SpaceSelector>,
        id: ReviewId,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        undo: bool,
    },
}

impl ReviewMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::AwaitReview { .. } => Lifetime::Resumed,
            Self::RequestReview { .. }
            | Self::PendingReviews
            | Self::SubmitReview { .. }
            | Self::CancelReview { .. }
            | Self::ListReviews { .. }
            | Self::ShowReview { .. }
            | Self::CheckPrGate { .. }
            | Self::VouchReview { .. } => Lifetime::Reply,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ReviewPiece(pub String);

impl ReviewMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::PendingReviews => true,
            Self::RequestReview { .. }
            | Self::SubmitReview { .. }
            | Self::CancelReview { .. }
            | Self::ListReviews { .. }
            | Self::ShowReview { .. }
            | Self::AwaitReview { .. }
            | Self::CheckPrGate { .. }
            | Self::VouchReview { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::PendingReviews
            | Self::ListReviews { .. }
            | Self::ShowReview { .. }
            | Self::AwaitReview { .. }
            | Self::CheckPrGate { .. } => true,
            Self::RequestReview { .. }
            | Self::SubmitReview { .. }
            | Self::CancelReview { .. }
            | Self::VouchReview { .. } => false,
        }
    }
}

impl ReviewMethod {
    /// A review runs on its workspace's machine, which keeps its threads,
    /// and a wait's answer comes as that machine writes it.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::RequestReview { .. }
            | Self::SubmitReview { .. }
            | Self::CancelReview { .. }
            | Self::ListReviews { .. }
            | Self::ShowReview { .. }
            | Self::CheckPrGate { .. }
            | Self::VouchReview { .. } => Forwarding::Online,
            Self::AwaitReview { .. } => Forwarding::Streamed,
            // Without a target, it goes only where the caller's machine
            // asks each machine for those it keeps.
            Self::PendingReviews => Forwarding::Online,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::CheckPrGate { workspace }
            | Self::RequestReview {
                request:
                    crate::reviews::ReviewRequest {
                        target: crate::reviews::RequestTarget::Space { space: workspace },
                        ..
                    },
            } => Some(Target::Space(workspace)),
            Self::PendingReviews
            | Self::RequestReview {
                request:
                    crate::reviews::ReviewRequest {
                        target: crate::reviews::RequestTarget::Pr { .. },
                        ..
                    },
            } => None,
            Self::CancelReview { workspace, .. }
            | Self::SubmitReview { workspace, .. }
            | Self::ListReviews { workspace, .. }
            | Self::ShowReview { workspace, .. }
            | Self::AwaitReview { workspace, .. }
            | Self::VouchReview { workspace, .. } => workspace.as_ref().map(Target::Space),
        }
    }
}
