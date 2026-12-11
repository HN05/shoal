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
