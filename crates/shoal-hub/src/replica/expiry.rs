use std::{collections::BTreeMap, time::Duration};

use shoal_ids::member_ids::MemberId;
use shoal_protocol::change_log::Sequence;

use super::rows::StoredRow;
use crate::time::UnixTime;

/// As long as the store keeps its state entries, so a member that was
/// offline for less learns of every removal since its cursor.
pub(crate) const REMOVALS_KEPT: Duration = Duration::from_secs(24 * 60 * 60);

/// The removal markers to forget, and for each of their machines the
/// highest number among them, through which a cursor no longer resumes.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Expired<'a> {
    pub(crate) rows: Vec<&'a StoredRow>,
    pub(crate) through: BTreeMap<MemberId, Sequence>,
}

/// The removal markers recorded at least [`REMOVALS_KEPT`] before `now`.
pub(crate) fn expired<'a>(
    rows: impl IntoIterator<Item = &'a StoredRow>,
    now: UnixTime,
) -> Expired<'a> {
    let mut expired = Expired::default();
    for row in rows {
        let Some(removed_at) = row.removed_at else {
            continue;
        };
        if removed_at + REMOVALS_KEPT > now {
            continue;
        }
        let through = (expired.through.entry(row.machine.clone())).or_insert(row.sequence);
        *through = (*through).max(row.sequence);
        expired.rows.push(row);
    }
    expired
}

#[cfg(test)]
mod tests;
