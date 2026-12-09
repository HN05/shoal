use super::*;

#[test]
fn a_paused_machine_says_since_when() {
    let now = UnixTime::from_seconds(1_800_000_000);
    let mut member = Member::unlisted("desk".to_owned().into());
    assert_eq!(paused(&member, now), "");
    member.capacity = Some(shoal_protocol::placement::snapshot::Capacity {
        paused: Some(now),
        ..Default::default()
    });
    assert_eq!(
        paused(&member, now),
        format!("paused {}", now.local_ago(now))
    );
}

#[test]
fn a_connected_machine_without_a_capacity_is_undescribed_with_why() {
    use shoal_protocol::hub::{
        MemberKind,
        placement::{Unreportable, Unreported},
    };

    let now = UnixTime::from_seconds(1_800_000_000);
    let mut member = Member::unlisted("devmini".to_owned().into());
    member.connected = true;
    let error = anyhow::anyhow!("approval request 8.1 has an invalid record");
    member.unreported = Some(Unreported::new(Unreportable::Report, &error));
    assert_eq!(state(&member, now).0, "undescribed");
    member.hub = true;
    assert_eq!(state(&member, now).0, "hub, undescribed");
    member.hub = false;
    let overview = Overview {
        listener: serde_json::from_value(
            serde_json::json!({"address": null, "url": "http://hub.example:7777"}),
        )
        .unwrap(),
        members: vec![member.clone()],
        revoked: Vec::new(),
        rollout: None,
    };
    let rows = member_rows(&overview, Palette::stdout(false));
    assert!(
        rows[0]
            .ends_with("could not report its spaces: approval request 8.1 has an invalid record"),
        "{}",
        rows[0]
    );
    member.capacity = Some(Default::default());
    assert_eq!(state(&member, now).0, "connected");
    member.kind = MemberKind::Device;
    member.capacity = None;
    assert_eq!(state(&member, now).0, "connected");
}

#[test]
fn a_machine_s_row_shows_its_stage_in_the_rollout() {
    use shoal_protocol::hub::rollouts::{MachineStage, Rollout, Stage};

    let member = Member::unlisted("laptop".to_owned().into());
    let mut overview = Overview {
        listener: serde_json::from_value(
            serde_json::json!({"address": null, "url": "http://hub.example:7777"}),
        )
        .unwrap(),
        members: vec![member.clone()],
        revoked: Vec::new(),
        rollout: None,
    };
    assert_eq!(stage(&overview, &member), "");
    overview.rollout = Some(Rollout {
        target: "1.4.0".into(),
        schema: None,
        started_at: UnixTime::from_seconds(1),
        machines: vec![MachineStage {
            member: member.id.clone(),
            name: "laptop".into(),
            hub: false,
            stage: Stage::Staged,
        }],
        end: None,
    });

    assert_eq!(stage(&overview, &member), "staged");
}
