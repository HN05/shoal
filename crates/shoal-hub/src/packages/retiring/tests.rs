use super::*;
use crate::{
    packages::tests::{hub, kept, report, send},
    stand_in::StandIn,
};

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
        hub.record_space_claim(&desk, &space, (None, true))
            .await
            .unwrap();
    }
    let laptop = MemberId::from("laptop".to_owned());
    let retired = vec![SpaceId::from("plan".to_owned())];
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
    let spaces = vec![SpaceId::from("plan".to_owned())];
    assert_eq!(
        hub.retire(&StandIn::default().without_spaces(), spaces.clone())
            .await,
        spaces
    );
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
