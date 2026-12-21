use shoal_protocol::hub::packages::Destination;

use super::*;
use crate::{
    members::{links, record::OpenLink},
    packages::handovers::claims::{Connected, record_takeover, taken_from},
    packages::handovers::decide::Event,
    packages::tests::{hub, report, send},
};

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
            (hub.record_space_claim(&claimer, &space, (None, takeover.then_some(0)), 0)
                .await)
                .is_ok()
        }
    };
    assert!(!claim(&desk, "fix", true).await);
    assert!(!claim(&laptop, "plan", true).await);
    assert!(claim(&desk, "plan", false).await);
    assert!(takeovers(&hub).await.is_empty());
    assert!(claim(&desk, "plan", true).await);
    assert_eq!(takeovers(&hub).await, [SpaceId::from("plan".to_owned())]);
}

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
        record_takeover(tx, &plan, &desk, connected, 0).map(drop)
    });
    taken.await
}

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
        (&member, Report::Whole(vec![space]), 0),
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
    let claimed = hub
        .record_space_claim(&desk, &plan, (None, Some(0)), 0)
        .await;
    assert!(claimed.is_err());
    assert!(takeovers(&hub).await.is_empty());
}

#[tokio::test]
async fn a_completion_after_the_package_cannot_override_the_new_owners_undo() -> Result<()> {
    use shoal_protocol::hub::notices::{CompletionNotice, Notice, NoticeId, ThreadChange};
    let root = tempfile::tempdir()?;
    let hub = hub(&root, "", &["laptop", "desk", "observer"]).await;
    let space = SpaceId::from("plan");
    let laptop = MemberId::from("laptop");
    let desk = MemberId::from("desk");
    report(&hub, "laptop", &["plan"]).await;
    send(&hub, "laptop", "plan", b"plan").await?;
    hub.record_space_claim(&desk, &space, (None, Some(10)), 0)
        .await?;
    report(&hub, "desk", &["plan"]).await;
    hub.record_handover((&laptop, &space), Event::Retired)
        .await?;
    for (sender, number, change) in [
        (&desk, 12, ThreadChange::Completed),
        (&desk, 13, ThreadChange::Undone),
        (&laptop, 10, ThreadChange::Completed),
        (&laptop, 19, ThreadChange::Completed),
        (&laptop, 20, ThreadChange::Completed),
        (&laptop, 20, ThreadChange::Completed),
        (&laptop, 21, ThreadChange::Restored),
    ] {
        if number == 20 {
            hub.record_space_claim(&laptop, &space, (None, None), 20)
                .await?;
        }
        let id = NoticeId {
            sender: sender.clone(),
            number,
        };
        let notice = Notice::Threads {
            opener: space.clone(),
            order: None,
            change,
        };
        let reply = hub.accept_notice(id, notice).await?;
        assert!(matches!(reply, Reply::Delivered), "{reply:?}");
    }
    let calls = crate::test_support::held_calls(&hub.store.state());
    let mut db = crate::test_support::with_machines(&[]);
    let tx = crate::test_support::write(&mut db)?;
    let mut seen = Vec::new();
    for (receiver, call) in calls {
        if receiver.as_str() != "observer" {
            continue;
        }
        let Call::DeliverNotice {
            id,
            notice: Notice::Threads { opener, change, .. },
        } = call
        else {
            panic!("{call:?}");
        };
        seen.push(id.number);
        crate::notices::take_thread_change(&tx, &opener, id.number, change)?;
    }
    assert_eq!(seen, [12, 13, 10, 21]);
    assert_eq!(
        crate::notices::sequence(&tx.state(), &space).completion,
        Some(CompletionNotice::Undone(13))
    );
    Ok(())
}
