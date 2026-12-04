use crate::{
    packages::{
        Continuation,
        handovers::{claims, decide::Event},
        tests::{hub, kept, report},
    },
    stand_in::StandIn,
};

use super::*;

/// A paused hub's own package of `space`, as it keeps one to hand the
/// space over.
async fn keep_own(hub: &Hub, own: &MemberId, space: &SpaceId) {
    std::fs::create_dir_all(hub.package_directory()).unwrap();
    let incoming = tempfile::tempdir_in(hub.package_directory()).unwrap();
    let file = incoming.path().join("package.shoal");
    std::fs::write(&file, b"plan").unwrap();
    let sent = Sent {
        member: own.clone(),
        space: space.clone(),
        built_at: UnixTime::now(),
        arrived_at: UnixTime::now(),
        continuation: Continuation::default(),
        handed_over: true,
    };
    let incoming_file = tempfile::TempPath::try_from_path(&file).unwrap();
    hub.place_package(sent, 4, incoming_file).await.unwrap();
}

#[tokio::test]
async fn only_the_machine_the_hub_s_own_handed_a_space_to_takes_it_over_until_it_unpauses() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "[machine.hub]\nenabled = true\n", &["desk"]).await;
    let own = hub.own_member().await.unwrap();
    report(&hub, own.as_str(), &["plan"]).await;
    let (plan, desk) = (
        SpaceId::from("plan".to_owned()),
        MemberId::from("desk".to_owned()),
    );
    keep_own(&hub, &own, &plan).await;
    // The hub's own machine is always connected, so its package is no
    // takeover's of a machine away.
    let takeover = hub.record_space_claim(&desk, &plan, (None, true)).await;
    assert!(takeover.is_err());
    let destination = Destination::Machine(crate::packages::tests::decision("desk"));
    (hub.record_placed((&own, &plan), None, &destination))
        .await
        .unwrap();
    hub.release_own(&own, &plan).await.unwrap();
    let continuing = Event::Continue { to: desk.clone() };
    (hub.record_handover((&own, &plan), continuing))
        .await
        .unwrap();
    (hub.record_space_claim(&desk, &plan, (None, true)))
        .await
        .unwrap();
    let answered = Event::Continued { answered: true };
    (hub.record_handover((&own, &plan), answered))
        .await
        .unwrap();
    // Unpaused, the hub retires its copy and forgets the takeover.
    hub.stay_own(&StandIn::default().without_spaces()).await;
    let taken = hub.store.read(move |tx| claims::taken_from(tx, &own));
    assert!(taken.await.unwrap().is_empty());
    assert_eq!(kept(&hub, "plan"), None);
}

#[tokio::test]
async fn the_hub_continues_its_own_machine_s_release_while_that_machine_awaits_its_outcome() {
    use crate::packages::{
        handing_over::decide::Event as Handing, handovers::records as handovers,
    };
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "[machine.hub]\nenabled = true\n", &["desk"]).await;
    let own = hub.own_member().await.unwrap();
    report(&hub, own.as_str(), &["plan"]).await;
    let plan = SpaceId::from("plan".to_owned());
    keep_own(&hub, &own, &plan).await;
    let destination = Destination::Machine(crate::packages::tests::decision("desk"));
    (hub.record_placed((&own, &plan), None, &destination))
        .await
        .unwrap();
    let id = plan.clone();
    (hub.store)
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_space(tx, &id)?;
            let at = UnixTime::from_seconds(1);
            for event in [Handing::Begin { at }, Handing::Delivered] {
                super::super::records::change(tx, &id, event)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    // The machine holds its release's claim until it records the outcome.
    let releasing = hub.record_releasing(&plan).await.unwrap();
    hub.release_own(&own, &plan).await.unwrap();
    let continuing = tokio::spawn({
        let hub = hub.clone();
        let daemon: std::sync::Arc<dyn Daemon> =
            std::sync::Arc::new(StandIn::default().continuing_none());
        async move { hub.keep_continuing(&daemon).await }
    });
    // The desk is not connected, so the space stays here once asked.
    let asked = tokio::time::timeout(crate::stand_in::HANG, async {
        loop {
            let (own, plan) = (own.clone(), plan.clone());
            let read = hub
                .store
                .read(move |tx| handovers::of_space(tx, &own, &plan));
            if read.await.unwrap().is_none() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    });
    asked.await.unwrap();
    releasing.release().await.unwrap();
    continuing.abort();
}
