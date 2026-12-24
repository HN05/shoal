use shoal_core::config::Config;
use shoal_core::test_support::stalls::guard;
use shoal_daemon_base::claims::ClaimKind;

use super::*;
use crate::stand_in;

const LISTED: Conditions = Conditions {
    spaced: true,
    listed: true,
};

async fn recorded_space(hub: &Hub, id: &str) -> SpaceId {
    let id = SpaceId::from(id.to_owned());
    let recorded = id.clone();
    (hub.store)
        .write(move |tx| shoal_store::test_support::seeds::bare_space(tx, &recorded))
        .await
        .unwrap();
    id
}

async fn recorded_of(hub: &Hub, id: &SpaceId) -> Sends {
    let standing = states::standing(&hub.store.state(), id);
    standing.unwrap().sends
}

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
    let look = hub
        .record_look(&id, "a".into(), first, LISTED)
        .await
        .unwrap();
    assert_eq!(look, Look::Send("a".into()));
    assert_eq!(recorded_of(&hub, &id).await.unsent_since, Some(first));
    record_sent(&hub, &id, "a").await;
    let look = hub
        .record_look(&id, "a".into(), first, LISTED)
        .await
        .unwrap();
    assert_eq!(look, Look::Current);
    assert_eq!(recorded_of(&hub, &id).await.unsent_since, None);
    let later = first + Duration::from_secs(1);
    let look = hub
        .record_look(&id, "b".into(), later, LISTED)
        .await
        .unwrap();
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
    hub.record_look(&id, "a".into(), now, LISTED).await.unwrap();
    let unsent = || hub.unsent_since(&hub.store.state(), &id).unwrap();
    assert_eq!(unsent(), None);
    hub.member.told(Classified {
        availability: Availability::Intermittent,
        reason: AvailabilityReason::Set,
    });
    assert_eq!(unsent(), Some(now));
}

#[tokio::test]
async fn a_space_whose_package_the_hub_lacks_needs_one_again() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::from_toml("").unwrap()).await;
    for id in ["kept", "dropped"] {
        let id = recorded_space(&hub, id).await;
        record_sent(&hub, &id, "a").await;
    }
    let lacking = ["dropped", "removed"].map(|id| SpaceId::from(id.to_owned()));
    let lacks = move |tx: &Write<'_>| states::lacking(tx, &lacking, UnixTime::now());
    hub.store.write(lacks).await.unwrap();
    let now = UnixTime::now();
    for (id, needs) in [("kept", Look::Current), ("dropped", Look::Send("a".into()))] {
        let id = SpaceId::from(id.to_owned());
        assert_eq!(
            hub.record_look(&id, "a".into(), now, LISTED).await.unwrap(),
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
        () = guard("a refused claim", hub.claims.refused.notified()) => {}
    }
    assert_eq!(recorded_of(&hub, &plan).await.tried_at, None);
    drop(hub.try_upload(&fix).await.unwrap());
    under_way.release().await.unwrap();
    let tried = guard("the next upload attempt", next).await;

    drop(tried.unwrap());
    assert!(recorded_of(&hub, &plan).await.tried_at.is_some());
}

#[test]
fn a_task_space_stays_out_of_packages() {
    let path = std::path::Path::new("/repo");
    let mut space = shoal_protocol::test_support::chat("seed", Some("repo"), "chat", path);
    let none = HashSet::new();
    assert!(packages_hold(&space, (&none, &none)));
    space.instead.task = Some(shoal_protocol::model::SpaceTask::SeedBuild);
    assert!(!packages_hold(&space, (&none, &none)));
}

#[test]
fn a_claim_at_its_first_step_stays_out_of_packages() {
    let path = std::path::Path::new("/repo");
    let space = shoal_protocol::test_support::chat("claimed", Some("repo"), "chat", path);
    let (recording, none) = (HashSet::from([space.id.clone()]), HashSet::new());
    assert!(!packages_hold(&space, (&recording, &none)));
}

#[test]
fn a_workspace_still_preparing_goes_once_a_package_carries_its_preparation() {
    let path = std::path::Path::new("/w/topic");
    let mut workspace = shoal_protocol::test_support::workspace("topic", "repo", "topic", path);
    workspace.repository.worktree.state = WorkspaceState::Preparing;
    let space = shoal_protocol::test_support::space(&workspace);
    let (none, carried) = (HashSet::new(), HashSet::from([space.id.clone()]));
    assert!(!packages_hold(&space, (&none, &none)));
    assert!(packages_hold(&space, (&none, &carried)));
}

#[tokio::test]
async fn a_send_ends_only_on_the_sends_it_began() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let plan = recorded_space(&hub, "plan").await;
    let (upload, began) = hub.try_upload(&plan).await.unwrap();
    upload.release().await.unwrap();
    let id = plan.clone();
    hub.store
        .write(move |tx| shoal_store::test_support::seeds::forget_space(tx, &id))
        .await
        .unwrap();
    let id = recorded_space(&hub, "plan").await;
    hub.store
        .write(move |tx| states::end(tx, &id, began, Event::Kept { state: "a" }))
        .await
        .unwrap();
    assert_eq!(recorded_of(&hub, &plan).await, Sends::default());
}

#[tokio::test(start_paused = true)]
async fn a_final_package_waits_for_a_report_that_lists_its_space() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let daemon = stand_in::StandIn::default().package_state("a");
    let link = crate::test_support::linked();
    let path = std::path::Path::new("/repo");
    let [plan, other] = ["plan", "other"]
        .map(|id| shoal_protocol::test_support::chat(id, Some("repo"), "chat", path));
    for space in [&plan, &other] {
        recorded_space(&hub, space.id.as_str()).await;
    }
    let tried = async |space: &Space| recorded_of(&hub, &space.id).await.tried_at.is_some();

    let mut sent =
        std::pin::pin!(hub.send_current_packages(&daemon, &link.opener, vec![plan.clone()], false));
    tokio::select! {
        () = &mut sent => panic!("sent a package of a space the hub does not list"),
        () = tokio::time::sleep(crate::reports::LISTED_WAIT / 2) => {}
    }
    assert!(!tried(&plan).await);
    let listing = HashSet::from([plan.id.clone()]);
    hub.reported
        .took(1, std::sync::Arc::new(listing), Default::default());
    sent.await;
    assert!(tried(&plan).await);

    (hub.send_current_packages(&daemon, &link.opener, vec![other.clone()], false)).await;
    assert!(!tried(&other).await);
}
