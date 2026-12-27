use shoal_core::test_support::repository;
use shoal_daemon_base::alerts::{About, AlertKind, NewAlert};
use shoal_daemon_base::signals::Wake;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use super::tell_agent;
use crate::follow_ups::{FollowUp, FollowUps};
use crate::model::Workspace;
use crate::stand_in::Fixture;

async fn lead_and_child(manager: &Fixture) -> (Workspace, Workspace) {
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager.register_repository(checkout.to_str().unwrap().into(), None, None);
    let repo = repo.await.unwrap();
    let lead = manager.create_workspace(&repo.id, "lead".into(), None, None, None);
    let lead = lead.await.unwrap();
    let parent = SpaceSelector::id(&lead.id);
    let child = (manager.spaces)
        .create_child(
            &**manager,
            &parent,
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    (lead, child)
}

fn unread(manager: &Fixture, recipient: Option<&SpaceId>) -> Vec<(AlertKind, String, bool)> {
    let state = manager.store.state();
    let kept = shoal_daemon_base::alerts::unread_of(&state, recipient);
    let resent = kept.into_iter().map(|alert| alert.resent());
    resent
        .map(|alert| (alert.kind, alert.message, alert.wakes))
        .collect()
}

fn blocked(child: &Workspace) -> NewAlert {
    let about = About::space(&child.name, &child.id);
    NewAlert::shoal(AlertKind::SpaceBlocked, about, "blocked".into())
}

#[tokio::test]
async fn an_alert_goes_to_the_agent_that_runs_above_its_space() {
    let manager = Fixture::new().await;
    let (lead, child) = lead_and_child(&manager).await;
    manager.run_agent(&lead.id).await;
    // Without an agent of its own, the child's lead acts there, so the
    // child's events go past the lead.
    manager.run_agent(&child.id).await;
    let alerting = manager.spaces.alerting(&*manager).await;
    let alert = blocked(&child);

    let notified = (manager.store)
        .write(move |tx| alerting.notify(tx, alert))
        .await
        .unwrap();

    assert_eq!(notified, FollowUps::wake(Wake::Messages));
    let told = [(AlertKind::SpaceBlocked, "blocked".to_owned(), true)];
    assert_eq!(unread(&manager, Some(&lead.id)), told);
    assert_eq!(unread(&manager, None), []);
}

#[tokio::test]
async fn an_alert_with_no_agent_above_goes_to_the_user() {
    let manager = Fixture::new().await;
    let (_, child) = lead_and_child(&manager).await;
    let alerting = manager.spaces.alerting(&*manager).await;
    let alert = blocked(&child);

    let notified = (manager.store)
        .write(move |tx| alerting.notify(tx, alert))
        .await
        .unwrap();

    assert_eq!(notified, FollowUps::call(FollowUp::UserAlertsRecorded));
    assert_eq!(unread(&manager, None).len(), 1);
}

#[tokio::test]
async fn an_agents_alert_keeps_its_wake_and_goes_with_a_failed_write() {
    let manager = Fixture::new().await;
    let (_, child) = lead_and_child(&manager).await;
    let (records, id) = (manager.spaces.records.clone(), child.id.clone());
    let quiet = NewAlert::shoal(AlertKind::ReadEnded, About::default(), "gone".into());
    let failed = quiet.clone();

    let told = (manager.store)
        .write(move |tx| tell_agent(tx, &*records, &id, &quiet))
        .await
        .unwrap();
    let (records, id) = (manager.spaces.records.clone(), child.id.clone());
    (manager.store)
        .write(move |tx| -> anyhow::Result<()> {
            let _rolled_back = tell_agent(tx, &*records, &id, &failed.waking(true))?;
            anyhow::bail!("the disk is full")
        })
        .await
        .unwrap_err();

    assert_eq!(told, FollowUps::wake(Wake::Messages));
    let kept = [(AlertKind::ReadEnded, "gone".to_owned(), false)];
    assert_eq!(unread(&manager, Some(&child.id)), kept);
}
