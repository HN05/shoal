use super::*;
use crate::directory::Held;
use crate::{
    packages::tests::{hub, kept, report, send},
    stand_in::StandIn,
};
use shoal_core::test_support::stalls::guard;
use shoal_protocol::hub::directory::Report;

#[tokio::test]
async fn a_retired_takeover_goes_with_the_machine_s_package_and_the_others_wait() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan", "fix"]).await;
    send(&hub, "laptop", "plan", b"plan").await.unwrap();
    send(&hub, "laptop", "fix", b"fix").await.unwrap();
    let desk = MemberId::from("desk".to_owned());
    for space in ["plan", "fix"] {
        let space = SpaceId::from(space.to_owned());
        hub.record_space_claim(&desk, &space, (None, Some(0)), 0)
            .await
            .unwrap();
    }
    let laptop = MemberId::from("laptop".to_owned());
    let retired = SpaceId::from("plan".to_owned());
    let follow_ups = (hub.store)
        .write(move |tx| forget_retired(tx, &laptop, &retired))
        .await
        .unwrap();
    hub.follow_up(follow_ups);
    hub.delete_ended_packages().await;
    let laptop = MemberId::from("laptop".to_owned());
    let waiting = claims::taken_from(&hub.store.state(), &laptop);
    assert_eq!(waiting.unwrap(), [SpaceId::from("fix".to_owned())]);
    assert_eq!(kept(&hub, "plan"), None);
    assert_eq!(kept(&hub, "fix").as_deref(), Some(&b"fix"[..]));
}

#[tokio::test]
async fn a_space_the_returning_machine_no_longer_has_counts_as_retired() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &[]).await;
    let plan = SpaceId::from("plan".to_owned());
    assert!(
        hub.retire(&StandIn::default().without_spaces(), &plan)
            .await
    );
}

#[tokio::test]
async fn a_copy_a_move_takes_stays_unretired_without_alerting_the_user() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &[]).await;
    let plan = shoal_protocol::test_support::chat("plan", None, "chat", root.path());
    let daemon = (StandIn::default().moving(plan)).telling_user(&hub.notifications);
    let plan = SpaceId::from("plan".to_owned());
    assert!(!hub.retire(&daemon, &plan).await);
    let alerts = hub.notifications.list(true, 10).await.unwrap();
    assert!(alerts.is_empty(), "{alerts:?}");
}

#[tokio::test]
async fn a_kept_move_has_its_machine_retire_the_spaces_taken_from_it() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan"]).await;
    send(&hub, "laptop", "plan", b"plan").await.unwrap();
    let (laptop, desk) = (
        MemberId::from("laptop".to_owned()),
        MemberId::from("desk".to_owned()),
    );
    let plan = SpaceId::from("plan".to_owned());
    (hub.record_space_claim(&desk, &plan, (None, Some(0)), 0))
        .await
        .unwrap();
    let (asked, mut retirements) = tokio::sync::mpsc::unbounded_channel();
    let link = crate::test_support::answering(move |call| match call {
        Call::Retire { space } => {
            asked.send(space).unwrap();
            Reply::Retired(true)
        }
        _ => Reply::Delivered,
    });
    let registration = hub.links.register(&laptop, "laptop").unwrap();
    registration.serve_calls(link.opener.clone());

    hub.hear_move_kept(&laptop).await;

    assert_eq!(
        guard("the retirement", retirements.recv()).await.unwrap(),
        plan
    );
}

fn member(id: &str) -> MemberId {
    MemberId::from(id.to_owned())
}

fn space(id: &str) -> SpaceId {
    SpaceId::from(id.to_owned())
}

/// Desk takes `plan` over from laptop, which stays listed until desk reports.
async fn claimed_by_desk(hub: &Arc<Hub>) {
    report(hub, "laptop", &["plan"]).await;
    send(hub, "laptop", "plan", b"plan").await.unwrap();
    (hub.record_space_claim(&member("desk"), &space("plan"), (None, Some(0)), 0))
        .await
        .unwrap();
}

/// Desk moves `plan` back to laptop, which reports it.
async fn moved_back(hub: &Arc<Hub>) {
    report(hub, "laptop", &[]).await;
    let ticket = shoal_ids::move_tickets::MoveTicket::generate();
    (hub.record_space_claim(&member("laptop"), &space("plan"), (Some(&ticket), None), 0))
        .await
        .unwrap();
    report(hub, "desk", &[]).await;
    report(hub, "laptop", &["plan"]).await;
}

/// The spaces the hub asks laptop to retire once its link opens.
async fn asked_once_the_link_opens(hub: &Arc<Hub>) -> Vec<SpaceId> {
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let answered = asked.clone();
    let link = crate::test_support::answering(move |call| match call {
        Call::Retire { space } => {
            answered.lock().unwrap().push(space);
            Reply::Retired(true)
        }
        _ => Reply::Delivered,
    });
    let laptop = member("laptop");
    let registration = hub.links.register(&laptop, "laptop").unwrap();
    registration.serve_calls(link.opener.clone());
    let calls = hub.links.calls(&laptop).unwrap();
    (hub.clone()).retire_taken_over(laptop, calls).await;
    asked.lock().unwrap().clone()
}

async fn returns_after_a_retirement_that_answered(answer: Result<Reply>) {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    claimed_by_desk(&hub).await;
    report(&hub, "desk", &["plan"]).await;
    let answer = std::sync::Mutex::new(Some(answer));
    let ask = |_| std::future::ready(answer.lock().unwrap().take().unwrap());
    hub.have_retired(&member("laptop"), ask).await;
    assert_eq!(
        claims::taken_from(&hub.store.state(), &member("laptop")).unwrap(),
        [space("plan")]
    );

    moved_back(&hub).await;

    assert_eq!(asked_once_the_link_opens(&hub).await, Vec::<SpaceId>::new());
    assert_eq!(
        claims::taken_from(&hub.store.state(), &member("laptop")).unwrap(),
        Vec::<SpaceId>::new()
    );
}

#[tokio::test]
async fn a_space_moved_back_after_its_retirement_s_answer_was_lost_stays() {
    returns_after_a_retirement_that_answered(Err(anyhow::anyhow!("the link dropped"))).await;
}

#[tokio::test]
async fn a_space_moved_back_after_the_user_removed_the_copy_that_did_not_retire_stays() {
    returns_after_a_retirement_that_answered(Ok(Reply::Retired(false))).await;
}

#[tokio::test]
async fn a_space_restored_after_the_machine_that_took_it_over_removed_it_stays() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    claimed_by_desk(&hub).await;
    report(&hub, "desk", &["plan"]).await;
    report(&hub, "laptop", &[]).await;
    report(&hub, "desk", &[]).await;

    (hub.record_restore_claim(&member("laptop"), &space("plan")))
        .await
        .unwrap();
    report(&hub, "laptop", &["plan"]).await;

    assert_eq!(asked_once_the_link_opens(&hub).await, Vec::<SpaceId>::new());
}

#[tokio::test]
async fn a_machine_moving_a_space_back_retires_nothing_before_it_reports_it() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    claimed_by_desk(&hub).await;
    report(&hub, "desk", &["plan"]).await;
    report(&hub, "laptop", &[]).await;
    let ticket = shoal_ids::move_tickets::MoveTicket::generate();
    (hub.record_space_claim(&member("laptop"), &space("plan"), (Some(&ticket), None), 0))
        .await
        .unwrap();

    assert_eq!(asked_once_the_link_opens(&hub).await, Vec::<SpaceId>::new());
}

#[tokio::test]
async fn a_copy_still_listed_after_another_machine_s_takeover_claim_retires() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    claimed_by_desk(&hub).await;

    assert_eq!(asked_once_the_link_opens(&hub).await, [space("plan")]);
    assert_eq!(
        claims::taken_from(&hub.store.state(), &member("laptop")).unwrap(),
        Vec::<SpaceId>::new()
    );
}

#[tokio::test]
async fn a_retirement_that_fails_keeps_the_answers_of_the_others() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan", "fix"]).await;
    for id in ["plan", "fix"] {
        send(&hub, "laptop", id, id.as_bytes()).await.unwrap();
        (hub.record_space_claim(&member("desk"), &space(id), (None, Some(0)), 0))
            .await
            .unwrap();
    }
    let ask = |call| {
        std::future::ready(match call {
            Call::Retire { space } if space.as_str() == "fix" => Err(anyhow::anyhow!("timed out")),
            _ => Ok(Reply::Retired(true)),
        })
    };

    hub.have_retired(&member("laptop"), ask).await;

    let waiting = claims::taken_from(&hub.store.state(), &member("laptop"));
    assert_eq!(waiting.unwrap(), [space("fix")]);
}

#[test]
fn a_diverged_copy_s_alert_names_the_checkpoint_it_handed_its_work_on_as() {
    let mut retired = Retired {
        opens: "shoal start --copy plan --checkpoint 3 opens it as a copy".to_owned(),
        handed_on: None,
    };
    let kept_here = diverged_message("plan (s7)", &retired);
    assert!(kept_here.contains("--checkpoint 3"), "{kept_here}");
    assert!(!kept_here.contains("machine desk"), "{kept_here}");
    retired.handed_on = Some(shoal_protocol::hub::packages::HandedOn {
        machine: "desk".to_owned(),
        checkpoint: shoal_ids::checkpoint_numbers::CheckpointNumber::new(9),
    });
    let handed_on = diverged_message("plan (s7)", &retired);
    assert!(
        handed_on.contains("machine desk keeps that work as checkpoint 9"),
        "{handed_on}"
    );
}

#[tokio::test]
async fn a_takeover_whose_claim_was_abandoned_ends_once_its_machine_s_link_opens() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    claimed_by_desk(&hub).await;
    let heard = (hub.store)
        .write(crate::directory::next_revision)
        .await
        .unwrap();
    let desk = member("desk");
    let abandoned = (&desk, Report::Whole(Vec::new()), 0);
    (hub.record_report(
        &StandIn::default(),
        abandoned,
        (Held::default(), None),
        Some(heard),
    ))
    .await
    .unwrap();
    let claimant = crate::directory::space_claims::claimant(&hub.store.state(), &space("plan"));
    assert_eq!(claimant, None);

    assert_eq!(asked_once_the_link_opens(&hub).await, Vec::<SpaceId>::new());

    let waiting = claims::taken_from(&hub.store.state(), &member("laptop"));
    assert_eq!(waiting.unwrap(), Vec::<SpaceId>::new());
    let placed = (hub.store).write(|tx| {
        let (laptop, plan) = (member("laptop"), space("plan"));
        let handover = super::super::handovers::Handover::of(&plan);
        handovers::place(tx, (&laptop, &plan), handover).map(|_| ())
    });
    placed.await.unwrap();
}
