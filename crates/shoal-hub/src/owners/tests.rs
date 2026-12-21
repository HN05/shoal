use std::sync::{Arc, Mutex};

use anyhow::{Context as _, anyhow};

use shoal_protocol::space_names::SpaceSelector;

use super::*;
use crate::refusal::{Reason, Refusal};

#[test]
fn a_claim_whose_answer_never_came_may_stand_and_any_other_failure_took_none() {
    let lost: anyhow::Result<()> = Err(session::Unanswered("the link closed".into()).into());
    let lost = lost.context("claim space 7").unwrap_err();
    assert!(matches!(ClaimFailure::of(lost), ClaimFailure::Unknown(_)));
    let refused = anyhow!("the machine the space moves from gave the move up");
    assert!(matches!(
        ClaimFailure::of(refused),
        ClaimFailure::Refused(_)
    ));
    let unlinked = Refusal::new(Reason::MachineUnreachable, "not connected to the hub");
    assert!(matches!(
        ClaimFailure::of(unlinked.into()),
        ClaimFailure::Unreachable(_)
    ));
}

async fn checked(moved_away: bool, claimed: Reply) -> (Result<u64>, Vec<Call>) {
    let root = tempfile::tempdir().unwrap();
    let machine = crate::stand_in::hub(&root, shoal_core::config::Config::default()).await;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hearing = heard.clone();
    let _link = crate::test_support::join_stand_in(&machine, "laptop", move |call| {
        hearing.lock().unwrap().push(call.clone());
        match call {
            Call::Owner { .. } => Reply::Owner(Some(SpaceOwner {
                machine: desk(),
                space: SpaceSelector::Number(SpaceNumber::new(2)),
                moved_away,
            })),
            Call::ClaimRestored { .. } => claimed.clone(),
            _ => Reply::Delivered,
        }
    })
    .await;
    let daemon = crate::stand_in::StandIn::default();
    let id = SpaceId::from("a".to_owned());
    let checked = async {
        machine.refuse_live_elsewhere(&daemon, &id).await?;
        machine.claim_restored(&daemon, &id).await?;
        Ok(crate::notices::floor(&machine.store.state()))
    }
    .await;
    let heard = heard.lock().unwrap().clone();
    (checked, heard)
}

fn desk() -> shoal_protocol::hub::Member {
    shoal_protocol::hub::Member {
        id: MemberId::from("desk".to_owned()),
        number: Default::default(),
        name: "desk".into(),
        version: None,
        joined_at: shoal_protocol::time::UnixTime::from_seconds(0),
        last_seen: None,
        connected: true,
        restarting_until: None,
        hub: true,
        availability: None,
        capacity: None,
        speeds: Default::default(),
        exclusive: None,
        unreported: None,
    }
}

#[tokio::test]
async fn a_restore_refuses_a_space_another_machine_runs() {
    let (checked, heard) = checked(
        false,
        Reply::Claimed {
            number: None,
            notice_floor: 12,
        },
    )
    .await;
    let refused = checked.unwrap_err().to_string();
    assert!(refused.contains("runs on machine desk"), "{refused}");
    assert!(
        !heard
            .iter()
            .any(|call| matches!(call, Call::ClaimRestored { .. })),
        "{heard:?}"
    );
}

#[tokio::test]
async fn a_restore_claims_a_space_its_machine_reported_moved_away() {
    let (checked, heard) = checked(
        true,
        Reply::Claimed {
            number: None,
            notice_floor: 12,
        },
    )
    .await;
    assert_eq!(checked.unwrap(), 12);
    let a = SpaceId::from("a".to_owned());
    let claimed = |call: &Call| matches!(call, Call::ClaimRestored { space } if *space == a);
    assert!(heard.iter().any(claimed), "{heard:?}");
}

#[tokio::test]
async fn a_restore_fails_when_the_hub_refuses_its_claim() {
    let refused = Reply::Failed {
        message: "machine spare claims the space".into(),
    };
    let (checked, _) = checked(true, refused).await;
    let refused = format!("{:#}", checked.unwrap_err());
    assert!(refused.contains("spare claims the space"), "{refused}");
}

#[tokio::test]
async fn a_takeover_issues_notices_after_changes_the_hub_already_accepted() -> Result<()> {
    let root = tempfile::tempdir()?;
    let machine = crate::stand_in::hub(&root, Default::default()).await;
    let _link = crate::test_support::join_stand_in(&machine, "desk", |call| {
        assert!(
            matches!(
                call,
                Call::Claim {
                    takeover_through: Some(10),
                    ..
                }
            ),
            "{call:?}"
        );
        Reply::Claimed {
            number: None,
            notice_floor: 20,
        }
    })
    .await;
    let daemon = crate::stand_in::StandIn::default();
    machine
        .claim_taken_over(&daemon, &SpaceId::from("chat"), 10)
        .await
        .unwrap();
    assert_eq!(crate::notices::floor(&machine.store.state()), 20);
    Ok(())
}
