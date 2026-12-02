use shoal_core::config::Config;
use shoal_daemon_base::claims::ClaimKind;

use super::*;
use crate::stand_in;

fn recorded(sent: Option<&str>, tried: Option<UnixTime>) -> Recorded {
    Recorded {
        sent: sent.map(str::to_owned),
        tried_at: tried,
        unsent_since: None,
    }
}

#[test]
fn a_space_needs_a_package_only_once_it_changed_and_the_last_try_is_old_enough() {
    let now = UnixTime::now();
    let state = || "b".to_owned();
    assert_eq!(
        look(&recorded(Some("b"), Some(now)), state(), now, true),
        Look::Current
    );
    assert_eq!(
        look(&recorded(None, None), state(), now, true),
        Look::Send(state())
    );
    let lately = now - Duration::from_secs(60);
    assert_eq!(
        look(&recorded(Some("a"), Some(lately)), state(), now, true),
        Look::Wait(SEND_EVERY - Duration::from_secs(60))
    );
    let long_ago = now - SEND_EVERY;
    assert_eq!(
        look(&recorded(Some("a"), Some(long_ago)), state(), now, true),
        Look::Send(state())
    );
}

#[test]
fn a_machine_at_risk_sends_a_changed_space_without_waiting() {
    let now = UnixTime::now();
    let lately = recorded(Some("a"), Some(now - Duration::from_secs(60)));
    assert_eq!(
        look(&lately, "b".into(), now, false),
        Look::Send("b".into())
    );
    assert_eq!(look(&lately, "a".into(), now, false), Look::Current);
}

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

/// What the machine recorded of the packages of the space `id`.
async fn recorded_of(hub: &Hub, id: &SpaceId) -> Recorded {
    let id = id.clone();
    hub.store.read(move |tx| load(tx, &id)).await.unwrap()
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
    let sent = id.clone();
    (hub.store)
        .write(move |tx| record_sent(tx, &sent, "a"))
        .await
        .unwrap();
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
        (hub.store)
            .write(move |tx| record_sent(tx, &id, "a"))
            .await
            .unwrap();
    }
    let lacking = [SpaceId::from("dropped".to_owned())];
    (hub.store)
        .write(move |tx| forget_sent_of(tx, &lacking))
        .await
        .unwrap();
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
    assert!(packageable(&space));
    space.instead.task = Some(shoal_protocol::model::SpaceTask::SeedBuild);
    assert!(!packageable(&space));
}
