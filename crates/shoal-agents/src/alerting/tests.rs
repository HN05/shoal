use shoal_daemon_base::alerts::AlertKind;
use shoal_daemon_base::notifications::Alerted;

use super::*;
use crate::stand_in::Fixture;

fn user_alerted() -> FollowUps {
    FollowUps::alerted(Alerted {
        user: true,
        ..Alerted::default()
    })
}

#[tokio::test]
async fn an_alert_commits_with_its_write_and_an_identical_unread_one_collapses() {
    let fixture = Fixture::new().await;
    let alerting = fixture.agents.alerting().await;
    let (name, id) = (SpaceName::from("work"), SpaceId::from("work"));
    let notified = (fixture.agents.store)
        .write(move |tx| {
            let kind = AlertKind::RecoveryBlocked;
            let first = alerting.notify_space(tx, (&name, &id), kind, "stays stopped".into())?;
            let again = alerting.notify_space(tx, (&name, &id), kind, "stays stopped".into())?;
            Ok((first, again))
        })
        .await
        .unwrap();
    assert_eq!(notified, (user_alerted(), FollowUps::default()));
    assert_eq!(
        fixture.user_alerts(),
        [(
            AlertKind::RecoveryBlocked,
            Some(SpaceId::from("work")),
            "stays stopped".into()
        )]
    );
}

#[tokio::test]
async fn a_new_user_alert_wakes_the_followers_of_the_users_alerts_after_commit() {
    let fixture = Fixture::new().await;
    let mut followed = fixture.agents.notifications.watch();
    followed.mark_unchanged();
    (fixture.agents)
        .follow_up(&*fixture.daemon, FollowUps::default())
        .await;
    assert!(!followed.has_changed().unwrap());
    (fixture.agents)
        .follow_up(&*fixture.daemon, user_alerted())
        .await;
    assert!(followed.has_changed().unwrap());
}
