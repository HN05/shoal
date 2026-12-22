use super::*;
use crate::stand_in::Fixture;
use shoal_protocol::alerts::AlertKind;

#[tokio::test]
async fn only_the_first_failure_in_a_run_notifies_the_chat() {
    let fixture = Fixture::new().await;
    let space = fixture.chat("retry").await;
    let alerting = fixture.agents.alerting().await;
    let (id, chat) = (ExecutionId::from("retry"), space.clone());
    let notified = fixture
        .agents
        .store
        .write(move |tx| {
            let name = "retry".into();
            let failed = TurnFailure::ServerError;
            let first = record(tx, &alerting, (&name, &chat), &id, failed, "failed".into())?;
            let failed = TurnFailure::Overloaded;
            let later = record(tx, &alerting, (&name, &chat), &id, failed, "again".into())?;
            assert_eq!(failure(&tx.state(), &id), Some(TurnFailure::Overloaded));
            Ok((first, later))
        })
        .await
        .unwrap();
    let alerted = shoal_daemon_base::notifications::Alerted {
        user: true,
        ..Default::default()
    };
    assert_eq!(
        notified,
        (FollowUps::alerted(alerted), FollowUps::default())
    );
    let alerts = fixture.user_alerts();
    assert_eq!(
        alerts,
        [(AlertKind::TurnFailed, Some(space), "failed".into())]
    );
}
