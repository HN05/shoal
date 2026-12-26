use shoal_ids::report_ids::ReportId;
use shoal_protocol::runs::ENDED_BY_STOP;

use crate::handed_runs::{get, tests::record_run};
use crate::stand_in::Fixture;

fn argv() -> Vec<String> {
    vec!["cargo".to_owned(), "test".to_owned()]
}

#[tokio::test]
async fn a_kept_command_ends_the_run_that_ran_it_in_the_same_write() {
    let fixture = Fixture::new().await;
    let api = fixture.workspace("api").await;
    let space = api.id.clone();
    (fixture.agents.store)
        .write(move |tx| {
            record_run(tx, &space);
            Ok(())
        })
        .await
        .unwrap();
    let agents = &fixture.agents;

    let kept = (argv(), ReportId::generate());
    (agents.keep_ended_command(&*fixture.daemon, &api.id, kept, Some("run".into())))
        .await
        .unwrap();

    let saved = agents.saved(&api.id).await.unwrap();
    let commands: Vec<_> = saved.commands.into_iter().map(|saved| saved.argv).collect();
    assert_eq!(commands, [argv()]);
    let run = get(&agents.store.state(), &"run".into()).unwrap();
    let result = run.ended.and_then(|ended| ended.result);
    assert_eq!(result.map(|result| result.code), Some(ENDED_BY_STOP));
}

#[tokio::test]
async fn a_kept_command_ends_no_run_of_another_space() {
    let fixture = Fixture::new().await;
    let (api, web) = (
        fixture.workspace("api").await,
        fixture.workspace("web").await,
    );
    let space = web.id.clone();
    (fixture.agents.store)
        .write(move |tx| {
            record_run(tx, &space);
            Ok(())
        })
        .await
        .unwrap();
    let agents = &fixture.agents;

    let kept = (argv(), ReportId::generate());
    let ended = agents.keep_ended_command(&*fixture.daemon, &api.id, kept, Some("run".into()));
    assert!(ended.await.is_err());

    assert!(agents.saved(&api.id).await.unwrap().commands.is_empty());
    assert!(
        get(&agents.store.state(), &"run".into())
            .unwrap()
            .ended
            .is_none()
    );
}
