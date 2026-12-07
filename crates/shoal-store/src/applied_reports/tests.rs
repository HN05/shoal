use anyhow::bail;
use rusqlite::Connection;

use super::*;
use crate::test_support::{migrated, write};

/// Reports as their records keep them.
pub(super) fn samples() -> Vec<AppliedReport> {
    vec![AppliedReport {
        id: ReportId::from("report"),
        applied_at: UnixTime::from_seconds(1_795_721_037),
    }]
}

/// Apply `report` in a transaction of its own, counting it in `applied`.
fn apply(db: &mut Connection, report: &ReportId, applied: &mut u32) -> Result<Option<()>> {
    let tx = write(db)?;
    let applied = apply_once(&tx, report, |_| {
        *applied += 1;
        Ok(())
    })?;
    tx.commit()?;
    Ok(applied)
}

#[test]
fn a_report_sent_again_applies_once() -> Result<()> {
    let mut db = migrated()?;
    let report = ReportId::from("run");
    let mut applied = 0;
    assert_eq!(apply(&mut db, &report, &mut applied)?, Some(()));
    assert_eq!(apply(&mut db, &report, &mut applied)?, None);
    assert_eq!(applied, 1);
    Ok(())
}

#[test]
fn a_report_whose_application_failed_applies_when_sent_again() -> Result<()> {
    let mut db = migrated()?;
    let report = ReportId::from("run");
    let tx = write(&mut db)?;
    let failed = apply_once(&tx, &report, |_| -> Result<()> { bail!("disk full") });
    assert!(failed.is_err());
    drop(tx);
    let mut applied = 0;
    apply(&mut db, &report, &mut applied)?;
    assert_eq!(applied, 1);
    Ok(())
}

#[test]
fn a_report_applied_longer_ago_than_kept_is_forgotten() -> Result<()> {
    let mut db = migrated()?;
    let (old, new) = (ReportId::from("old"), ReportId::from("new"));
    let tx = write(&mut db)?;
    let then = UnixTime::now();
    apply_once_at(&tx, &old, then, |_| Ok(()))?;
    let later = then + KEPT_FOR + Duration::from_secs(1);
    apply_once_at(&tx, &new, later, |_| Ok(()))?;
    let kept: Vec<_> = (tx.state().all::<AppliedKind>())
        .map(|report| report.id.to_string())
        .collect();
    assert_eq!(kept, ["new"]);
    Ok(())
}
