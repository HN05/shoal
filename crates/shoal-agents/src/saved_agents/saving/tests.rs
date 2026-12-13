use super::*;
use crate::stand_in::Fixture;
use shoal_ids::report_ids::ReportId;

fn make_test() -> Vec<String> {
    vec!["make".into(), "test".into()]
}

#[tokio::test]
async fn a_stopped_command_sent_again_after_a_resume_took_it_stays_taken() {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("stopped").await.id;
    let execution = ExecutionId::from("command");
    let report = ReportId::generate();
    let agents = &fixture.agents;
    (agents.save_stopped_command(
        &*fixture.daemon,
        &space,
        &execution,
        (make_test(), report.clone()),
    ))
    .await
    .unwrap();
    // A resume takes it.
    (agents.forget_saved_for_test(&*fixture.daemon, std::slice::from_ref(&execution)))
        .await
        .unwrap();

    // The wrapper sends it again, its answer lost to a disconnect.
    (agents.save_stopped_command(&*fixture.daemon, &space, &execution, (make_test(), report)))
        .await
        .unwrap();

    let saved = agents.saved_entries(&space).await.unwrap();
    assert!(saved.is_empty(), "{saved:?}");
}

#[tokio::test]
async fn a_stopped_command_the_store_refuses_fails_to_be_kept() {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("stopped").await.id;
    let execution = ExecutionId::from("command");
    // The store refuses the record, as it does once the disk is full.
    (fixture.agents.store)
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER refuse BEFORE INSERT ON log WHEN NEW.kind='saved_work'
                 BEGIN SELECT RAISE(FAIL, 'database or disk is full'); END",
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let kept = (fixture.agents)
        .save_stopped_command(
            &*fixture.daemon,
            &space,
            &execution,
            (make_test(), ReportId::generate()),
        )
        .await;

    assert!(kept.is_err(), "{kept:?}");
}
