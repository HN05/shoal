use shoal_core::config::Config;
use shoal_daemon_base::claims::ClaimKind;

use super::*;
use crate::stand_in;

/// The space `id`, recorded in `hub`'s store.
async fn recorded_space(hub: &Hub, id: &str) -> SpaceId {
    let id = SpaceId::from(id.to_owned());
    let recorded = id.clone();
    (hub.store)
        .write(move |tx| shoal_store::test_support::seeds::bare_space(tx, &recorded))
        .await
        .unwrap();
    id
}

/// What the machine recorded of sending the packages of the space `id`.
async fn recorded_of(hub: &Hub, id: &SpaceId) -> Sends {
    let id = id.clone();
    let standing = hub.store.read(move |tx| states::standing(tx, &id));
    standing.await.unwrap().sends
}

/// Record that the hub kept a package of the space `id` that holds `state`.
async fn record_sent(hub: &Hub, id: &SpaceId, state: &'static str) {
    let id = id.clone();
    let kept = move |tx: &Write<'_>| states::change(tx, &id, Event::Kept { state }).map(drop);
    hub.store.write(kept).await.unwrap();
}

#[tokio::test]
async fn an_unchanged_space_needs_no_package_and_a_change_records_since_when() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::from_toml("").unwrap()).await;
    let id = recorded_space(&hub, "plan").await;
    let first = UnixTime::now();
    let look = hub.record_look(&id, "a".into(), first, true).await.unwrap();
    assert_eq!(look, Look::Send("a".into()));
    assert_eq!(recorded_of(&hub, &id).await.unsent_since, Some(first));
    record_sent(&hub, &id, "a").await;
    let look = hub.record_look(&id, "a".into(), first, true).await.unwrap();
    assert_eq!(look, Look::Current);
    assert_eq!(recorded_of(&hub, &id).await.unsent_since, None);
    let later = first + Duration::from_secs(1);
    let look = hub.record_look(&id, "b".into(), later, true).await.unwrap();
    assert_eq!(look, Look::Send("b".into()));
    assert_eq!(recorded_of(&hub, &id).await.unsent_since, Some(later));
}

#[tokio::test]
async fn only_an_intermittent_machine_reports_since_when_a_package_lacks_changes() {
    use shoal_protocol::hub::availability::{AvailabilityReason, Classified};
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::from_toml("").unwrap()).await;
    let id = recorded_space(&hub, "plan").await;
    let now = UnixTime::now();
    hub.record_look(&id, "a".into(), now, true).await.unwrap();
    assert!(hub.unsent_changes().await.unwrap().is_empty());
    hub.member.told(Classified {
        availability: Availability::Intermittent,
        reason: AvailabilityReason::Set,
    });
    let unsent = hub.unsent_changes().await.unwrap();
    assert_eq!(unsent.get(&id), Some(&now));
}

#[tokio::test]
async fn a_space_whose_package_the_hub_lacks_needs_one_again() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::from_toml("").unwrap()).await;
    for id in ["kept", "dropped"] {
        let id = recorded_space(&hub, id).await;
        record_sent(&hub, &id, "a").await;
    }
    // A space removed here while the link was down is lacking too.
    let lacking = ["dropped", "removed"].map(|id| SpaceId::from(id.to_owned()));
    let lacks = move |tx: &Write<'_>| states::lacking(tx, &lacking, UnixTime::now());
    hub.store.write(lacks).await.unwrap();
    let now = UnixTime::now();
    for (id, needs) in [("kept", Look::Current), ("dropped", Look::Send("a".into()))] {
        let id = SpaceId::from(id.to_owned());
        assert_eq!(
            hub.record_look(&id, "a".into(), now, true).await.unwrap(),
            needs
        );
    }
}

#[tokio::test]
async fn a_machine_counts_each_change_of_its_availability() {
    use shoal_protocol::hub::availability::{AvailabilityReason, Classified};
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::from_toml("").unwrap()).await;
    let told = |availability| {
        hub.member.told(Classified {
            availability,
            reason: AvailabilityReason::Set,
        });
        hub.member.availability_changes()
    };
    let first = told(Availability::Intermittent);
    assert_eq!(told(Availability::Intermittent), first);
    // Away and back between two looks still counts.
    told(Availability::AlwaysOn);
    assert_eq!(told(Availability::Intermittent), first + 2);
}

#[tokio::test]
async fn a_space_s_next_upload_waits_for_the_one_under_way() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let plan = recorded_space(&hub, "plan").await;
    let fix = recorded_space(&hub, "fix").await;
    let upload = ClaimKind::PackageUpload;
    let under_way = hub.claim(upload, plan.as_str()).await.unwrap();

    let mut next = std::pin::pin!(hub.try_upload(&plan));
    tokio::select! {
        tried = &mut next => panic!("tried an upload while one was under way: {tried:?}"),
        () = hub.claims.refused.notified() => {}
    }
    assert_eq!(recorded_of(&hub, &plan).await.tried_at, None);
    // Another space's upload goes on meanwhile.
    drop(hub.try_upload(&fix).await.unwrap());
    under_way.release().await.unwrap();
    let tried = tokio::time::timeout(stand_in::HANG, next).await.unwrap();

    drop(tried.unwrap());
    assert!(recorded_of(&hub, &plan).await.tried_at.is_some());
}

#[test]
fn a_task_space_stays_out_of_packages() {
    let path = std::path::Path::new("/repo");
    let mut space = shoal_protocol::test_support::chat("seed", Some("repo"), "chat", path);
    let none = HashSet::new();
    assert!(packages_hold(&space, &none));
    space.instead.task = Some(shoal_protocol::model::SpaceTask::SeedBuild);
    assert!(!packages_hold(&space, &none));
}

/// A pooled claim this machine has yet to record whole stays out of every
/// package, since recovery records it again here from the hub's grant.
#[test]
fn a_claim_at_its_first_step_stays_out_of_packages() {
    let path = std::path::Path::new("/repo");
    let space = shoal_protocol::test_support::chat("claimed", Some("repo"), "chat", path);
    let recording = HashSet::from([space.id.clone()]);
    assert!(!packages_hold(&space, &recording));
}

#[tokio::test]
async fn a_send_ends_only_on_the_sends_it_began() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let plan = recorded_space(&hub, "plan").await;
    let (upload, began) = hub.try_upload(&plan).await.unwrap();
    upload.release().await.unwrap();
    // The space left and came back while the send ran.
    let (id, kept) = (plan.clone(), "a");
    let came_back = move |tx: &Write<'_>| {
        tx.execute("DELETE FROM spaces WHERE id=?1", [&id])?;
        shoal_store::test_support::seeds::bare_space(tx, &id)?;
        states::end(tx, &id, began, Event::Kept { state: kept })
    };
    hub.store.write(came_back).await.unwrap();
    assert_eq!(recorded_of(&hub, &plan).await, Sends::default());
}
