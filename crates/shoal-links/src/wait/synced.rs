//! The activity of a space's PRs that the review sync delivers to it,
//! which its polls leave out, as `docs/design/reviews.md` describes it.
use std::collections::HashMap;

use shoal_forge::updates::{ReviewSync, Snapshot};
use shoal_forge_types::items::{link::LinkKind, reference::ItemRef};
use shoal_ids::space_ids::SpaceId;

use crate::daemon::Daemon;

/// What the review sync delivers to the space `id` of each PR among
/// `observations`, by the PR's URL.
pub(super) fn synced_activity(
    daemon: &dyn Daemon,
    id: &SpaceId,
    observations: &[(String, Snapshot)],
) -> HashMap<String, ReviewSync> {
    (observations.iter())
        .filter_map(|(url, _)| {
            let pull = url.parse::<ItemRef>().ok()?;
            let synced = (pull.kind() == LinkKind::Pr)
                .then(|| daemon.reviews().synced_activity(id, &pull))??;
            Some((url.clone(), synced))
        })
        .collect()
}
