use super::*;
use crate::stand_in::Fixture;
use shoal_protocol::alerts::AlertKind;

#[tokio::test]
async fn only_the_first_failure_in_a_run_notifies_the_chat() {
    let fixture = Fixture::new().await;
    let space = fixture.chat("retry").await;
    fixture
        .agents
        .store
        .write(move |tx| {
            let id = ExecutionId::from("retry");
            let name = "retry".into();
            let first = record(
                tx,
                &space,
                &id,
                TurnFailure::ServerError,
                &name,
                "failed".into(),
            );
            assert_eq!(
                first,
                FollowUps::notify_space(&name, &space, AlertKind::TurnFailed, "failed".into())
            );
            let later = record(
                tx,
                &space,
                &id,
                TurnFailure::Overloaded,
                &name,
                "again".into(),
            );
            assert_eq!(later, FollowUps::default());
            assert_eq!(failure(&tx.state(), &id), Some(TurnFailure::Overloaded));
            Ok(())
        })
        .await
        .unwrap();
}
