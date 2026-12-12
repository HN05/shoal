use shoal_protocol::hub::packages::Destination;

use super::*;
use crate::{
    members::{links, record::OpenLink},
    packages::handovers::claims::{Connected, record_takeover, taken_from},
    packages::handovers::decide::Event,
    packages::tests::{hub, report, send},
};

/// Each space taken over from the laptop.
async fn takeovers(hub: &Hub) -> Vec<SpaceId> {
    let laptop = MemberId::from("laptop".to_owned());
    taken_from(&hub.store.state(), &laptop).unwrap()
}

#[tokio::test]
async fn a_takeover_s_claim_needs_another_machine_s_package_while_it_is_offline() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan", "fix"]).await;
    send(&hub, "laptop", "plan", b"plan").await.unwrap();
    let (desk, laptop) = (
        MemberId::from("desk".to_owned()),
        MemberId::from("laptop".to_owned()),
    );
    let claim = |claimer: &MemberId, space: &str, takeover: bool| {
        let (hub, claimer, space) = (hub.clone(), claimer.clone(), space.to_owned());
        async move {
            let space = SpaceId::from(space);
            (hub.record_space_claim(&claimer, &space, (None, takeover))
                .await)
                .is_ok()
        }
    };
    // Without a package, or of the machine's own space, a takeover is
    // refused; a plain claim takes nothing over.
    assert!(!claim(&desk, "fix", true).await);
    assert!(!claim(&laptop, "plan", true).await);
    assert!(claim(&desk, "plan", false).await);
    assert!(takeovers(&hub).await.is_empty());
    assert!(claim(&desk, "plan", true).await);
    assert_eq!(takeovers(&hub).await, [SpaceId::from("plan".to_owned())]);
}

/// Record the laptop's link open, as the hub registered it in this run,
/// then the desk's takeover of its space `plan`, which the laptop `handed`
/// over to it or not. The link registry in memory knows no link.
async fn take_over_from_linked_laptop(hub: &Hub, handed: bool) -> Result<()> {
    if handed {
        hand_to_desk(hub).await;
    }
    let run = hub.claims.run().as_str().to_owned();
    let own = hub.own_member().await.unwrap();
    let taken = hub.store.write(move |tx| {
        let (plan, desk, laptop) = (
            SpaceId::from("plan".to_owned()),
            MemberId::from("desk".to_owned()),
            MemberId::from("laptop".to_owned()),
        );
        let link = OpenLink {
            token: 1,
            run: run.clone(),
        };
        links::opened(tx, &laptop, link)?;
        let connected = Connected {
            run: &run,
            own: &own,
        };
        record_takeover(tx, &plan, &desk, connected).map(drop)
    });
    taken.await
}

/// Record that the hub asked the desk to continue the laptop's space
/// `plan`, which the laptop handed over.
async fn hand_to_desk(hub: &Hub) {
    let (laptop, plan) = (
        MemberId::from("laptop".to_owned()),
        SpaceId::from("plan".to_owned()),
    );
    let destination = Destination::Machine(crate::packages::tests::decision("desk"));
    let handover = (hub.record_placed((&laptop, &plan), &destination))
        .await
        .unwrap();
    hub.hear_release(&laptop, &plan, handover).await.unwrap();
    let to = MemberId::from("desk".to_owned());
    (hub.record_handover((&laptop, &plan), Event::Continue { to }))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_takeover_is_refused_once_the_space_s_machine_is_connected_again() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan"]).await;
    send(&hub, "laptop", "plan", b"plan").await.unwrap();
    let taken = take_over_from_linked_laptop(&hub, false).await;
    assert!(taken.is_err());
    assert!(takeovers(&hub).await.is_empty());
}

#[tokio::test]
async fn a_space_handed_over_is_taken_over_while_its_machine_is_still_connected() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan"]).await;
    send(&hub, "laptop", "plan", b"plan").await.unwrap();
    take_over_from_linked_laptop(&hub, true).await.unwrap();
    // It stays continuing until the call that asked the desk ends.
    assert!(takeovers(&hub).await.is_empty());
}

#[tokio::test]
async fn the_hub_writes_an_offline_machine_s_package_to_the_machine_that_takes_it_over() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan"]).await;
    send(&hub, "laptop", "plan", b"the package").await.unwrap();
    let (asked, answering) = crate::streams::exchange();
    let mut incoming = asked.incoming();
    let space = SpaceId::from("plan".to_owned());
    let desk = MemberId::from("desk".to_owned());
    hub.serve_fetch(&desk, &space, answering).await.unwrap();
    let mut fetched = Vec::new();
    while let Some(bytes) = incoming.next().await.unwrap() {
        fetched.extend(bytes);
    }
    assert_eq!(fetched, b"the package");
    let none = SpaceId::from("fix".to_owned());
    let (_, answering) = crate::streams::exchange();
    assert!(hub.serve_fetch(&desk, &none, answering).await.is_err());
}

/// Record `member`'s report that it moved its space `id` away, which keeps
/// it listed there until its end.
async fn report_moved_away(hub: &Hub, member: &str, id: &str) {
    use shoal_protocol::hub::directory::{Report, SpaceSummary};
    let space: SpaceSummary = serde_json::from_value(serde_json::json!({
        "id": id, "number": 1, "name": id, "parent": shoal_ids::space_ids::SpaceId::ROOT, "status": "working",
        "space_state": {
            "presence": {"state": "moving", "phase": "delivered"},
            "agent": {"state": "running", "turn": "idle"}, "work": {"blocked": false}, "retention": [],
        },
    }))
    .unwrap();
    let member = MemberId::from(member.to_owned());
    (hub.record_report(
        &crate::stand_in::StandIn::default(),
        (&member, Report::Whole(vec![space])),
        (crate::directory::Held::default(), None),
        None,
    ))
    .await
    .unwrap();
}

#[tokio::test]
async fn a_space_its_offline_machine_reported_moved_away_is_not_taken_over() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan"]).await;
    send(&hub, "laptop", "plan", b"plan").await.unwrap();
    report_moved_away(&hub, "laptop", "plan").await;
    let (desk, laptop, plan) = (
        MemberId::from("desk".to_owned()),
        MemberId::from("laptop".to_owned()),
        SpaceId::from("plan".to_owned()),
    );
    let kept = crate::packages::built_at_of(&hub.store.state(), &plan, &laptop).unwrap();
    assert!(kept.is_some());
    let claimed = hub.record_space_claim(&desk, &plan, (None, true)).await;
    assert!(claimed.is_err());
    assert!(takeovers(&hub).await.is_empty());
}
