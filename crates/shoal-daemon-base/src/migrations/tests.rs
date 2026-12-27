shoal_store::schema_tests!(super::SCHEMA);

#[test]
fn migration_13_keeps_each_claim_and_goes_on_with_their_ids() -> anyhow::Result<()> {
    use crate::claims::{ClaimId, ClaimKind, ClaimMode, DaemonRun, Wanted, records};
    use shoal_store::claims::{ClaimsKind, StoredClaim};
    use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

    let mut db = quiet_floor(&super::SCHEMA)?;
    migrate_to(&mut db, &super::SCHEMA, 12)?;
    db.execute_batch(
        r#"INSERT INTO claims(id) VALUES (3);
        INSERT INTO claim_states(id,mode,record)
            VALUES (3,'exclusive','{"kind":"space_items","daemon_run":"earlier"}');
        INSERT INTO claim_subjects(claim,subject) VALUES (3,'b'),(3,'a');"#,
    )?;
    migrate_to(&mut db, &super::SCHEMA, 13)?;

    let tx = shoal_store::test_support::write_with(&mut db, super::TESTED)?;
    let kept: Vec<StoredClaim> = tx.state().all::<ClaimsKind>().cloned().collect();
    let earlier = StoredClaim {
        id: ClaimId::for_test(3),
        kind: ClaimKind::SpaceItems,
        mode: ClaimMode::Exclusive,
        subjects: vec!["a".into(), "b".into()],
        daemon_run: "earlier".into(),
    };
    assert_eq!(kept, [earlier]);
    let next = records::take(&tx, &DaemonRun::new(), &Wanted::sole(ClaimKind::Registry));
    assert_eq!(next, Some(ClaimId::for_test(4)));
    Ok(())
}

#[test]
fn migration_23_splits_each_alert_from_its_recipient_s_receipt() -> anyhow::Result<()> {
    use super::alert_receipts::{alerts_without_recipients, receipts};
    use serde_json::json;
    use shoal_store::test_support::schemas::SourceRecords;

    let split = json!({ "id": 8, "seq": 4, "message": "split already" });
    let kept = json!({
        "id": 7, "seq": 3, "message": "done", "recipient_id": "work",
        "read": false, "wakes": true, "for_user": false, "attachments": ["/a"],
    });
    let records = SourceRecords::new(&[("alerts", vec![kept, split])])?;
    let receipt = json!({
        "alert_id": 7, "recipient_id": "work", "read": false, "wakes": true,
        "for_user": false, "attachments": ["/a"],
    });
    assert_eq!(receipts(&records.sources())?, [("7/work".into(), receipt)]);
    let alert = json!({ "id": 7, "seq": 3, "message": "done" });
    assert_eq!(
        alerts_without_recipients(&records.sources())?,
        [("7".into(), alert)]
    );
    Ok(())
}
