//! The reports the daemon applied, kept by the ID their sender gave them so
//! that a report sent again applies once, as docs/design/daemon.md describes.
use crate::{Key, Write};
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::report_ids::ReportId;
use shoal_protocol::time::UnixTime;
use std::time::Duration;

crate::stored_record! {
    /// A report the daemon applied, by its ID.
    pub(crate) AppliedKind(AppliedReport) kind applied_reports {
        fn key(report: &AppliedReport) -> Key {
            Key::new(report.id.as_str())
        }
    }
    schema = crate::CORE;
    writer = AppliedWriter;
    samples = tests::samples();
}

/// A report the daemon applied, and when.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct AppliedReport {
    id: ReportId,
    applied_at: UnixTime,
}

/// How long a report's ID is kept after the daemon applied it: longer than
/// any sender goes on sending a report again.
const KEPT_FOR: Duration = Duration::from_secs(24 * 60 * 60);

/// Apply the report `report` names with `apply`, in the caller's
/// transaction, unless the daemon applied it before; `None` then. A failure
/// of `apply` must roll the transaction back, so that the report applies
/// when it comes again.
pub fn apply_once<T>(
    db: &Write<'_>,
    report: &ReportId,
    apply: impl FnOnce(&Write<'_>) -> Result<T>,
) -> Result<Option<T>> {
    apply_once_at(db, report, UnixTime::now(), apply)
}

/// [`apply_once`] at `now`.
fn apply_once_at<T>(
    db: &Write<'_>,
    report: &ReportId,
    now: UnixTime,
    apply: impl FnOnce(&Write<'_>) -> Result<T>,
) -> Result<Option<T>> {
    forget_before(db, now - KEPT_FOR);
    let key = Key::new(report.as_str());
    if db.state().get::<AppliedKind>(&key).is_some() {
        return Ok(None);
    }
    let applied = AppliedReport {
        id: report.clone(),
        applied_at: now,
    };
    db.put(&AppliedWriter::new(), applied);
    apply(db).map(Some)
}

/// Forget the reports applied before `before`.
fn forget_before(db: &Write<'_>, before: UnixTime) {
    let state = db.state();
    let expired = (state.all::<AppliedKind>()).filter(|report| report.applied_at < before);
    for report in expired {
        db.remove(&AppliedWriter::new(), &Key::new(report.id.as_str()));
    }
}

#[cfg(test)]
mod tests;
