use std::time::Duration;

use shoal_protocol::{
    alerts::AlertKind,
    hub::packages::{Destination, HandoverId, HandoverPlacement, PackageStart},
    placement::{
        Placed, Placement, Reason,
        snapshot::{AgentStart, Lifetime, Request},
    },
};

use std::sync::Arc;

use anyhow::Result;

use super::records::{self, HandoverState};
use super::*;
use crate::{
    members::record::OpenLink,
    packages::tests::{decision, hub, kept, report},
    packages::{Continuation, Sent},
    stand_in::{self, HANG, StandIn},
    time::UnixTime,
};

/// A start of the laptop's agent, as a hand-over places it.
fn start() -> Request {
    Request {
        origin: None,
        base: None,
        agent: Some(AgentStart {
            agent: Some("claude".into()),
            mode: Some("chat".into()),
            ..AgentStart::default()
        }),
        lifetime: Lifetime::Lasting,
        caller: "laptop".into(),
        parent: None,
        skipped: Vec::new(),
        origin_elsewhere: false,
        caller_only: Vec::new(),
    }
}

fn member(id: &str) -> MemberId {
    MemberId::from(id.to_owned())
}

fn space(id: &str) -> SpaceId {
    SpaceId::from(id.to_owned())
}

/// What the hub writes back as the laptop hands its space `space` over
/// with the package `bytes`, and how it ends the stream.
async fn hand_over(hub: &Arc<Hub>, space: &str, bytes: &[u8]) -> (Vec<u8>, Result<()>) {
    let (asked, answering) = crate::streams::exchange();
    let (mut answer, mut package) = asked.duplex();
    let sent = Sent {
        member: member("laptop"),
        space: SpaceId::from(space.to_owned()),
        built_at: UnixTime::now(),
        arrived_at: UnixTime::now(),
        continuation: Continuation {
            start: Some(PackageStart::new_space(start())),
        },
        handed_over: true,
    };
    let daemon: Arc<dyn Daemon> = Arc::new(StandIn::default());
    hub.take_handover(&daemon, sent, answering).await.unwrap();
    package.write(bytes).await.unwrap();
    package.end(None).await;
    let mut written = Vec::new();
    loop {
        match answer.next().await {
            Ok(Some(bytes)) => written.extend(bytes),
            Ok(None) => return (written, Ok(())),
            Err(error) => return (written, Err(error)),
        }
    }
}

/// Continue the spaces released to `hub` in the background, on a daemon
/// that continues none of them.
fn keep_continuing(hub: &Arc<Hub>) {
    let hub = hub.clone();
    let daemon: Arc<dyn Daemon> = Arc::new(StandIn::default().continuing_none());
    tokio::spawn(async move { hub.keep_continuing(&daemon).await });
}

/// The state of the hand-over of `id` from the laptop, none once it ended.
async fn state(hub: &Hub, id: &str) -> Option<HandoverState> {
    let id = space(id);
    let recorded = records::of_space(&hub.store.state(), &member("laptop"), &id).unwrap();
    recorded.map(|recorded| recorded.standing.state)
}

/// Wait until the hand-over of `id` from the laptop ended.
async fn ended(hub: &Hub, id: &str) {
    let ended = tokio::time::timeout(HANG, async {
        while state(hub, id).await.is_some() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    ended.await.unwrap();
}

/// The first alert of `kind` the hub raises.
async fn alerted(hub: &Hub, kind: AlertKind) -> String {
    let raised = tokio::time::timeout(HANG, async {
        loop {
            let alerts = hub.notifications.list(false, 50).await.unwrap();
            if let Some(alert) = alerts.into_iter().find(|alert| alert.kind == kind) {
                return alert.message;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    raised.await.unwrap()
}

#[tokio::test]
async fn the_hub_keeps_a_handed_over_package_and_answers_where_its_space_goes() {
    let root = tempfile::tempdir().unwrap();
    let config = "[machine.hub]\nplacement = \"external\"\n";
    let hub = hub(&root, config, &["laptop"]).await;
    report(&hub, "laptop", &["plan"]).await;
    let own = hub.own_member().await.unwrap();
    stand_in::describe(&hub, &own, &["claude"]);
    let mut registration = hub.placers.register();
    let answering = async {
        let asked = registration.asked.recv().await.unwrap();
        // The machine shutting down is no place for its space.
        let machines = &asked.snapshot.machines;
        assert!(
            machines
                .iter()
                .all(|machine| machine.id.as_str() != "laptop")
        );
        assert_eq!(asked.snapshot.request.caller, own);
        let placement = Placement {
            ranked: vec![Placed {
                machine: own.clone(),
                reason: Reason::Caller {
                    lifetime: Lifetime::Lasting,
                },
            }],
            skipped: Vec::new(),
        };
        assert!(hub.placers.answer(asked.number, placement));
    };
    let ((written, ended_stream), ()) = tokio::join!(hand_over(&hub, "plan", b"plan"), answering);
    ended_stream.unwrap();
    let placement: Option<HandoverPlacement> = serde_json::from_slice(&written).unwrap();
    let Some(HandoverPlacement {
        handover,
        destination: Destination::Machine(decision),
    }) = placement
    else {
        panic!("{placement:?}");
    };
    assert_eq!(decision.machine, own);
    assert_eq!(kept(&hub, "plan").as_deref(), Some(&b"plan"[..]));
    assert_eq!(state(&hub, "plan").await, Some(HandoverState::Placed));
    // Only the laptop's word that it leaves the space continues it, once.
    let (laptop, plan) = (member("laptop"), space("plan"));
    keep_continuing(&hub);
    hub.hear_release(&laptop, &plan, handover).await.unwrap();
    assert!(hub.hear_release(&laptop, &plan, handover).await.is_err());
    // The stand-in continues nothing, so the user hears the space stays.
    let failed = alerted(&hub, AlertKind::HandoverFailed).await;
    assert!(failed.contains("stays on laptop"), "{failed}");
    ended(&hub, "plan").await;
    // The laptop is shutting down, so it retires nothing until it says it
    // stays, as once its shutdown was cancelled.
    assert!(hub.is_leaving(&laptop));
    hub.hear_stay(&StandIn::default(), &laptop).await;
    assert!(!hub.is_leaving(&laptop));
}

#[tokio::test]
async fn the_hub_continues_a_released_space_from_its_record_as_after_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    report(&hub, "laptop", &["plan"]).await;
    let (laptop, plan) = (member("laptop"), space("plan"));
    let desk = Destination::Machine(decision("desk"));
    let handover = (hub.record_placed((&laptop, &plan), &desk)).await.unwrap();
    hub.hear_release(&laptop, &plan, handover).await.unwrap();
    // Nothing continued it before the restart; its record alone does.
    keep_continuing(&hub);
    let failed = alerted(&hub, AlertKind::HandoverFailed).await;
    assert!(failed.contains("machine desk"), "{failed}");
    ended(&hub, "plan").await;
}

/// Hand the laptop's space `plan` over to a hub whose own machine cannot
/// launch its agent and that has no other machine connected, and release
/// it there.
async fn keep_on_hub(hub: &Arc<Hub>) {
    let handover = place_on_hub(hub).await;
    (hub.hear_release(&member("laptop"), &space("plan"), handover))
        .await
        .unwrap();
}

/// Have the laptop hand `plan` over where no machine can take it, so the
/// hub places it on itself and waits for the laptop's release; the
/// hand-over that placement records.
async fn place_on_hub(hub: &Arc<Hub>) -> HandoverId {
    let own = hub.own_member().await.unwrap();
    stand_in::describe(hub, &own, &[]);
    let (written, ended_stream) = hand_over(hub, "plan", b"plan").await;
    ended_stream.unwrap();
    let placement: Option<HandoverPlacement> = serde_json::from_slice(&written).unwrap();
    let placement = placement.expect("the hub places the space");
    assert_eq!(placement.destination, Destination::Hub);
    placement.handover
}

#[tokio::test]
async fn a_release_that_reaches_the_hub_after_it_answered_that_the_space_stays_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    report(&hub, "laptop", &["plan"]).await;
    let handover = place_on_hub(&hub).await;
    let (laptop, plan) = (member("laptop"), space("plan"));
    // The laptop asks about a release whose word is still on its way.
    let unchosen = hub.keep_unchosen(&laptop, vec![plan.clone()]).await;
    assert_eq!(unchosen.unwrap(), std::slice::from_ref(&plan));
    assert_eq!(state(&hub, "plan").await, None);
    assert!(hub.hear_release(&laptop, &plan, handover).await.is_err());
}

#[tokio::test]
async fn a_release_that_reaches_the_hub_after_a_later_placement_leaves_that_placement() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    report(&hub, "laptop", &["plan"]).await;
    let first = place_on_hub(&hub).await;
    let (laptop, plan) = (member("laptop"), space("plan"));
    // The first release's answer timed out, and the laptop asked about it.
    let unchosen = hub.keep_unchosen(&laptop, vec![plan.clone()]).await;
    assert_eq!(unchosen.unwrap(), std::slice::from_ref(&plan));
    let second = place_on_hub(&hub).await;
    assert_ne!(first, second);
    // The first release arrives only now.
    assert!(hub.hear_release(&laptop, &plan, first).await.is_err());
    assert_eq!(state(&hub, "plan").await, Some(HandoverState::Kept));
    // The second hand-over failed before its release, so the laptop keeps
    // the space once it is back.
    hub.hear_stay(&StandIn::default(), &laptop).await;
    assert_eq!(state(&hub, "plan").await, None);
}

#[tokio::test]
async fn the_hub_keeps_a_space_no_machine_can_take_until_one_connects() {
    use shoal_protocol::hub::availability::{AvailabilitySetting, Description};

    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan"]).await;
    keep_on_hub(&hub).await;
    keep_continuing(&hub);
    let desk = member("desk");
    let _link = hub.links.register(&desk, "desk").unwrap();
    let description = Description {
        battery: false,
        availability: AvailabilitySetting::AlwaysOn,
        takeover_after_minutes: Default::default(),
    };
    hub.describe_member(&desk, description).await.unwrap();
    let room = shoal_protocol::placement::snapshot::Capacity {
        launches: crate::stand_in::launching(&["claude"]),
        heavy_free: 1,
        light_free: true,
        ..Default::default()
    };
    let changes = shoal_protocol::hub::directory::Report::Changes {
        changed: Vec::new(),
        removed: Vec::new(),
    };
    let link = hub.links.token(&desk);
    hub.capacities
        .keep((&desk, link), &changes, Some(room), None);
    // The stand-in link continues nothing, so the user hears the hub tried
    // the desk.
    let failed = alerted(&hub, AlertKind::HandoverFailed).await;
    assert!(failed.contains("machine desk"), "{failed}");
}

#[tokio::test]
async fn a_space_the_hub_keeps_stays_on_its_machine_once_that_machine_is_back() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    report(&hub, "laptop", &["plan"]).await;
    keep_on_hub(&hub).await;
    let (laptop, plan) = (member("laptop"), space("plan"));
    hub.hear_stay(&StandIn::default(), &laptop).await;
    let stays = alerted(&hub, AlertKind::HandoverFailed).await;
    assert!(stays.contains("laptop is back"), "{stays}");
    assert_eq!(state(&hub, "plan").await, None);
    // A placement that ends after the laptop came back sends it nowhere.
    let placed = Event::Continue { to: member("desk") };
    hub.record_handover((&laptop, &plan), placed).await.unwrap();
    assert_eq!(state(&hub, "plan").await, None);
}

#[tokio::test]
async fn the_hub_keeps_a_space_it_cannot_launch_under_the_local_policy_too() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "[machine.hub]\nplacement = \"local\"\n", &["laptop"]).await;
    report(&hub, "laptop", &["plan"]).await;
    keep_on_hub(&hub).await;
}

#[tokio::test]
async fn a_space_the_hub_keeps_is_kept_no_longer_once_another_machine_takes_it_over() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan"]).await;
    keep_on_hub(&hub).await;
    // As `shoal restore` on the desk takes it over from the package.
    (hub.record_space_claim(&member("desk"), &space("plan"), (None, true)))
        .await
        .unwrap();
    assert_eq!(state(&hub, "plan").await, Some(HandoverState::Claimed));
}

#[tokio::test]
async fn another_machine_s_claim_is_refused_once_the_hub_placed_a_space_it_kept() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk", "server"]).await;
    report(&hub, "laptop", &["plan"]).await;
    keep_on_hub(&hub).await;
    let (laptop, plan) = (member("laptop"), space("plan"));
    let placed = Event::Continue { to: member("desk") };
    hub.record_handover((&laptop, &plan), placed).await.unwrap();
    // A restore on the server while the desk continues it.
    let claimed = (hub.record_space_claim(&member("server"), &plan, (None, true))).await;
    assert!(claimed.is_err());
    assert_eq!(state(&hub, "plan").await, Some(HandoverState::Continuing));
}

#[tokio::test]
async fn a_placement_after_the_machine_s_link_opened_again_sends_its_space_nowhere() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    report(&hub, "laptop", &["plan"]).await;
    keep_on_hub(&hub).await;
    let (laptop, plan) = (member("laptop"), space("plan"));
    let link = OpenLink {
        token: 1,
        run: hub.claims.run().as_str().to_owned(),
    };
    (hub.record_back(&StandIn::default(), &laptop, Some(link)))
        .await
        .unwrap();
    let placed = Event::Continue { to: member("desk") };
    hub.record_handover((&laptop, &plan), placed).await.unwrap();
    assert_eq!(state(&hub, "plan").await, None);
}

#[tokio::test]
async fn a_claim_whose_answer_was_lost_is_asked_again_as_claimed() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan"]).await;
    keep_on_hub(&hub).await;
    let (laptop, desk, plan) = (member("laptop"), member("desk"), space("plan"));
    let placed = Event::Continue { to: desk.clone() };
    hub.record_handover((&laptop, &plan), placed).await.unwrap();
    // The desk claimed it, and its answer never came back.
    (hub.record_space_claim(&desk, &plan, (None, true)))
        .await
        .unwrap();
    let lost = Event::Continued { answered: false };
    let lost = hub.record_handover((&laptop, &plan), lost).await;
    assert_eq!(lost.unwrap(), Step::Unchanged);
    assert_eq!(state(&hub, "plan").await, Some(HandoverState::Importing));
    // Asked again, the desk hears it claimed the space already.
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let link = crate::test_support::answering({
        let asked = asked.clone();
        move |call| {
            asked.lock().unwrap().push(call);
            shoal_protocol::hub::link::Reply::Delivered
        }
    });
    let registration = hub.links.register(&desk, "desk").unwrap();
    registration.serve_calls(link.opener.clone());
    keep_continuing(&hub);
    let claimed = tokio::time::timeout(HANG, async {
        while state(&hub, "plan").await != Some(HandoverState::Claimed) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    claimed.await.unwrap();
    let asked = asked.lock().unwrap();
    assert!(
        matches!(
            asked.as_slice(),
            [shoal_protocol::hub::link::Call::Continue { claimed: true, .. }]
        ),
        "{asked:?}"
    );
}

#[tokio::test]
async fn an_import_whose_answer_was_lost_ends_once_its_machine_reports_the_space() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan"]).await;
    keep_on_hub(&hub).await;
    let (laptop, desk, plan) = (member("laptop"), member("desk"), space("plan"));
    let placed = Event::Continue { to: desk.clone() };
    hub.record_handover((&laptop, &plan), placed).await.unwrap();
    (hub.record_space_claim(&desk, &plan, (None, true)))
        .await
        .unwrap();
    let lost = Event::Continued { answered: false };
    hub.record_handover((&laptop, &plan), lost).await.unwrap();
    // The desk's report drops the package an ask again would import, and
    // ends the import in the same write.
    report(&hub, "desk", &["plan"]).await;
    let kept = crate::packages::kept::of_space(&hub.store.state(), &plan).unwrap();
    assert!(
        kept.is_none(),
        "the hub keeps the package of a reported space"
    );
    assert_eq!(state(&hub, "plan").await, Some(HandoverState::Claimed));
}

/// Have the laptop hand `plan` over to the desk, which claims it and
/// imports it, then remove its copy before the desk reports the space, so
/// the directory lists no machine for it.
async fn imported_on_the_desk_and_removed_from_the_laptop(hub: &Arc<Hub>) {
    report(hub, "laptop", &["plan"]).await;
    keep_on_hub(hub).await;
    let (laptop, desk, plan) = (member("laptop"), member("desk"), space("plan"));
    let placed = Event::Continue { to: desk.clone() };
    hub.record_handover((&laptop, &plan), placed).await.unwrap();
    (hub.record_space_claim(&desk, &plan, (None, true)))
        .await
        .unwrap();
    report(hub, "laptop", &[]).await;
    assert_eq!(state(hub, "plan").await, Some(HandoverState::Importing));
    assert_eq!(crate::directory::owner(&hub.store.state(), &plan), None);
}

#[tokio::test]
async fn a_move_s_claim_is_refused_while_a_hand_over_imports_elsewhere_though_no_machine_is_listed()
{
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    imported_on_the_desk_and_removed_from_the_laptop(&hub).await;
    let (laptop, desk, plan) = (member("laptop"), member("desk"), space("plan"));
    // The desk's user moves the space to the laptop before the desk reports it.
    let claimed = hub.record_space_claim(&laptop, &plan, (None, false)).await;
    let refused = format!("{:#}", claimed.unwrap_err());
    assert!(refused.contains("over to machine desk"), "{refused}");
    let claimant = crate::directory::space_claims::claimant(&hub.store.state(), &plan);
    assert_eq!(claimant, Some(desk));
    // The desk's answer then leaves the space there.
    let answered = Event::Continued { answered: true };
    hub.record_handover((&laptop, &plan), answered)
        .await
        .unwrap();
    assert_eq!(state(&hub, "plan").await, Some(HandoverState::Claimed));
}

#[tokio::test]
async fn a_restore_finds_the_machine_a_hand_over_imports_on_though_no_machine_is_listed() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    imported_on_the_desk_and_removed_from_the_laptop(&hub).await;
    let (laptop, desk, plan) = (member("laptop"), member("desk"), space("plan"));
    let daemon = StandIn::default();
    let owner = hub
        .local_space_owner(&daemon, &plan, &laptop)
        .await
        .unwrap();
    let owner = owner.map(|owner| (owner.machine.id, owner.moved_away));
    assert_eq!(owner, Some((desk.clone(), false)));
    let seen_by_desk = hub.local_space_owner(&daemon, &plan, &desk).await.unwrap();
    assert!(seen_by_desk.is_none(), "{seen_by_desk:?}");
    let restored = hub.record_restore_claim(&laptop, &plan).await;
    let refused = format!("{:#}", restored.unwrap_err());
    assert!(refused.contains("desk"), "{refused}");
}
