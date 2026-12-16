use shoal_protocol::reviews::ReviewId;

use super::{Keeper, StoredThreadHold};
use crate::time::UnixTime;

/// The holds of the migration sample: each finding's review's, which the
/// migration derives, then the user's and a space's.
pub(super) fn records() -> Vec<StoredThreadHold> {
    let hold = |thread_id, keeper, reason: Option<&str>, created_at| StoredThreadHold {
        thread_id,
        keeper,
        reason: reason.map(str::to_owned),
        created_at: UnixTime::from_seconds(created_at),
    };
    let review = |review: i64, workspace: &str| Keeper::Review {
        review_id: ReviewId(review),
        workspace_id: workspace.into(),
    };
    vec![
        hold(1, review(4, "work"), None, 1795721037),
        hold(1, Keeper::User, Some("Keep the design note"), 1795721100),
        hold(2, review(5, "own"), None, 1795721037),
        hold(
            2,
            Keeper::Space {
                space_id: "lead".into(),
            },
            None,
            1795721100,
        ),
    ]
}
