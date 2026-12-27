use anyhow::Result;
use shoal_store::test_support::{migrated_with, write_with};

use super::*;

/// A withdrawn copy as its record keeps it.
pub(super) fn withdrawn_copies() -> Vec<WithdrawnCopy> {
    vec![WithdrawnCopy {
        delivery: DeliveryId::from("laptop:7"),
        withdrawn_at: UnixTime::from_seconds(5),
    }]
}

#[test]
fn a_withdrawal_is_remembered_for_as_long_as_its_copy_can_arrive() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let [first, second, third] = ["desk:1", "desk:2", "desk:3"].map(DeliveryId::from);
    let start = UnixTime::from_seconds(1_000_000);
    record(&tx, first.clone(), start);
    record(&tx, second.clone(), start + COPY_ARRIVES_WITHIN);
    assert!(is_withdrawn(&tx.state(), &first));
    let later = start + COPY_ARRIVES_WITHIN + Duration::from_secs(1);
    record(&tx, third.clone(), later);
    let kept = [first, second, third].map(|delivery| is_withdrawn(&tx.state(), &delivery));
    assert_eq!(kept, [false, true, true]);
    Ok(())
}
