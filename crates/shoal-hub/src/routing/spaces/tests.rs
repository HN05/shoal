use serde_json::json;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::directory::Kept;

use super::*;

#[test]
fn a_forwarded_request_names_its_space_by_id() {
    let selector = SpaceSelector::Number(7.into());
    let id = SpaceId::from("space-seven".to_owned());
    let named = serde_json::to_value(&selector).unwrap();
    let mut method = json!({"send_alert": {"to": {"space": {"space": named}}, "message": "7"}});
    bind_space(&mut method, &selector, &id).unwrap();
    let bound = serde_json::to_value(SpaceSelector::id(&id)).unwrap();
    assert_eq!(method["send_alert"]["to"]["space"]["space"], bound);
    assert_eq!(method["send_alert"]["message"], "7");
}

#[test]
fn binding_a_space_leaves_what_a_request_carries_alone() {
    use shoal_protocol::protocol::{CiMethod, ItemContext, Operation, RepoTarget};
    let selector = SpaceSelector::Number(7.into());
    let id = SpaceId::from("space-seven".to_owned());
    let context = ItemContext::Space {
        space: selector.clone(),
        repository: None,
    };
    let inputs = [("space".to_owned(), "7".to_owned())].into();
    let run = Operation::Ci(CiMethod::StartCiRun {
        target: RepoTarget::from(context),
        workflow: Some("ci.yml".into()),
        branch: None,
        inputs,
    });
    let mut method = serde_json::to_value(run).unwrap();
    bind_space(&mut method, &selector, &id).unwrap();
    let Operation::Ci(CiMethod::StartCiRun { target, inputs, .. }) =
        serde_json::from_value(method).unwrap()
    else {
        panic!("a CI run stays one");
    };
    let Some(ItemContext::Space { space, .. }) = target.context else {
        panic!("its target stays the space");
    };
    assert_eq!(space, SpaceSelector::id(&id));
    assert_eq!(inputs["space"], "7");
}

#[test]
fn an_offline_refusal_names_the_takeover_and_keeps_its_reason() {
    let refused: anyhow::Error = Refusal::new(Reason::NotReady, "machine laptop is offline").into();
    assert!(!in_transit(&refused));
    let named = naming_restore(refused, &SpaceSelector::Number(7.into()));
    assert_eq!(Reason::of(&named), Some(Reason::NotReady));
    assert!(named.to_string().ends_with("shoal restore s7"), "{named}");
}

#[test]
fn a_call_unanswered_on_its_way_keeps_its_type_without_a_takeover() {
    let unanswered = anyhow::Error::new(session::Unanswered("the link closed".into()));
    assert!(in_transit(&unanswered.context("forwarding")));
}

fn directory() -> Directory {
    let machine = |id: &str, number: u32| {
        json!({
            "id": id, "number": number, "kind": "machine", "name": id, "version": null,
            "joined_at": 1, "last_seen": null, "connected": false, "hub": false,
        })
    };
    let space = |machine: &str, id: &str, number: u64, parent: Option<&str>| {
        json!({
            "machine": machine,
            "id": id,
            "number": number,
            "name": id,
            "status": "working",
            "parent": parent.unwrap_or(shoal_ids::space_ids::SpaceId::ROOT),
            "reported_at": 0,
        })
    };
    serde_json::from_value(json!({
        "machines": [machine("desk", 1), machine("laptop", 2)],
        "spaces": [
            space("laptop", "coordinator", 1, None),
            space("desk", "child", 2, Some("coordinator")),
            space("desk", "stranger", 3, None),
            space("desk", "nine-here", 9, None),
            space("laptop", "nine-there", 9, None),
        ],
    }))
    .unwrap()
}

fn vouched(space: &str, everywhere: bool) -> Vouched {
    Vouched::Space(shoal_protocol::hub::routing::VouchedSpace {
        space: SpaceId::from(space.to_owned()),
        reads_every_space: everywhere,
        controls_every_space: everywhere,
        permissions: shoal_protocol::config::permissions::Permissions::of_mode(
            shoal_protocol::config::permissions::PermissionsConfig::KEY_DEFAULTS,
        ),
        granted: None,
        read_only: false,
        priority: shoal_protocol::priority::Priority::NORMAL,
        agent: None,
        chat_modes: Vec::new(),
    })
}

fn reported_to(caller: &Vouched, number: u32) -> Result<Body> {
    let directory = directory();
    let space = SpaceSelector::Number(number.into());
    let laptop = MemberId::from("laptop".to_owned());
    let (machine, listed) = listed_elsewhere(&directory, &laptop, &space)?.unwrap();
    reported(&directory, &listed, &machine, &space, caller)
}

#[test]
fn an_offline_machine_s_report_reaches_a_caller_whose_scope_reaches_the_space() {
    let Body::ReportedStatus(reported) = reported_to(&vouched("coordinator", false), 2).unwrap()
    else {
        panic!("expected a reported status");
    };
    assert_eq!(reported.space.space.id, SpaceId::from("child".to_owned()));
    assert!(reported_to(&Vouched::User, 3).is_ok());
    assert!(reported_to(&vouched("coordinator", true), 3).is_ok());
}

#[test]
fn an_offline_machine_s_report_reaches_a_space_the_caller_s_command_was_granted() {
    let Vouched::Space(mut space) = vouched("coordinator", false) else {
        unreachable!("a space's process")
    };
    space.granted = Some(Box::new(shoal_protocol::approvals::Grant {
        key: None,
        control: vec![SpaceId::from("stranger".to_owned())],
        read: Vec::new(),
        ..Default::default()
    }));
    let granted = Vouched::Space(space);
    assert!(reported_to(&granted, 3).is_ok());
    assert!(reported_to(&granted, 9).is_err());
}

#[test]
fn an_offline_machine_s_report_outside_the_scope_is_one_to_ask_to_reach() {
    let Vouched::Space(mut space) = vouched("coordinator", false) else {
        unreachable!("a space's process")
    };
    space.permissions = shoal_protocol::config::permissions::Permissions::of_mode(
        shoal_protocol::config::permissions::PermissionsConfig {
            control_any_space: Some(shoal_protocol::config::permissions::Acting::Propose),
            ..shoal_protocol::config::permissions::PermissionsConfig::KEY_DEFAULTS
        },
    );
    let Body::OutsideReach(outside) = reported_to(&Vouched::Space(space), 3).unwrap() else {
        panic!("expected a space to ask to reach");
    };
    let spaces: Vec<_> = outside
        .asking
        .into_iter()
        .filter_map(|asking| asking.space().cloned())
        .collect();
    assert_eq!(spaces, [SpaceId::from("stranger".to_owned())]);
}

#[test]
fn an_offline_machine_s_report_is_refused_outside_the_caller_s_scope() {
    let refused = reported_to(&vouched("coordinator", false), 3).unwrap_err();
    assert_eq!(Reason::of(&refused), Some(Reason::NotFound));
}

#[test]
fn a_space_is_found_on_other_machines_than_the_asker_s_only() {
    let directory = directory();
    let nine = SpaceSelector::Number(9.into());
    let desk = MemberId::from("desk".to_owned());
    let (machine, listed) = listed_elsewhere(&directory, &desk, &nine).unwrap().unwrap();
    assert_eq!(machine.name, "laptop");
    assert_eq!(listed.space.id, SpaceId::from("nine-there".to_owned()));
    let child = SpaceSelector::Number(2.into());
    assert!(
        listed_elsewhere(&directory, &desk, &child)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_removed_space_s_files_are_read_where_its_record_is() {
    let mut directory = directory();
    let keeper = |directory: &Directory, asker: &str| {
        let (asker, moved) = (MemberId::from(asker.to_owned()), "moved".to_owned());
        let selector = SpaceSelector::id(&SpaceId::from(moved));
        kept_elsewhere(directory, &asker, &selector, Keeps::Files).map(|m| m.name)
    };
    let kept = |kept: serde_json::Value| serde_json::from_value::<Vec<Kept>>(kept).unwrap();

    directory.kept = kept(json!([
        {"space": "moved", "machine": "desk", "keeps": "files"},
    ]));
    assert_eq!(keeper(&directory, "laptop").as_deref(), Some("desk"));
    assert_eq!(keeper(&directory, "desk"), None);

    // It moved from desk to laptop, which removed it.
    directory.kept = kept(json!([
        {"space": "moved", "machine": "desk", "keeps": "files"},
        {"space": "moved", "machine": "laptop", "keeps": "files"},
        {"space": "moved", "machine": "laptop", "keeps": "record"},
    ]));
    assert_eq!(keeper(&directory, "phone").as_deref(), Some("laptop"));
    assert_eq!(keeper(&directory, "desk").as_deref(), Some("laptop"));
    assert_eq!(keeper(&directory, "laptop"), None);
}

#[test]
fn an_unlisted_number_goes_to_the_connected_machine_holding_it() {
    let mut directory = directory();
    let (desk, laptop) = (
        MemberId::from("desk".to_owned()),
        MemberId::from("laptop".to_owned()),
    );
    assert!(
        held_elsewhere(&directory, &desk, &laptop).is_none(),
        "laptop is offline"
    );
    directory.machines[1].connected = true;
    let machine = held_elsewhere(&directory, &desk, &laptop).unwrap();
    assert_eq!(machine.name, "laptop");
    assert!(held_elsewhere(&directory, &laptop, &laptop).is_none());
}

#[tokio::test]
async fn a_spare_the_directory_lists_no_space_with_routes_to_its_connected_holder() {
    use crate::{
        identity::{Identity, KeyPair},
        stand_in::{self, StandIn},
        test_support::answering,
    };
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let daemon = StandIn::default();
    let from = hub.own_machine(&daemon).await.unwrap();
    let key = Identity::new(&KeyPair::generate().unwrap()).unwrap().public;
    let joined = move |tx: &shoal_store::Write<'_>| crate::members::join(tx, "laptop", &key);
    let laptop = hub.store.write(joined).await.unwrap();
    let whole = (
        &laptop,
        shoal_protocol::hub::directory::Report::Whole(Vec::new()),
        0,
    );
    let numbering = (hub.record_report(&daemon, whole, Default::default(), None))
        .await
        .unwrap();
    let link = answering(|_| shoal_protocol::hub::link::Reply::Delivered);
    let registration = hub.links.register(&laptop, "laptop").unwrap();
    registration.serve_calls(link.opener.clone());
    let route = |space: SpaceSelector| {
        let status = Operation::Space(SpaceMethod::SpaceStatus {
            space: space.clone(),
        });
        let request = Forwarded {
            caller: Vouched::User,
            method: serde_json::to_value(status).unwrap(),
            summary: "status".into(),
            space: None,
            unheard: false,
        };
        let from = from.clone();
        let hub = hub.clone();
        let daemon = &daemon;
        async move { hub.resolve_route(daemon, &from, &space, request).await }
    };
    let spare = SpaceSelector::Number(numbering.spares[0]);
    let Routed::To(passed) = route(spare).await.unwrap() else {
        panic!("the spare's holder gets no request");
    };
    assert_eq!(passed.machine.id, laptop);
    let unheld = route(SpaceSelector::Number(999.into())).await.unwrap();
    assert!(matches!(unheld, Routed::NoSpace));
}

#[test]
fn a_pooled_space_is_found_under_the_hub_s_machine_whoever_asks() {
    let mut directory = directory();
    let pooled = json!({
        "machine": "desk", "id": "waiting", "number": 7, "name": "waiting",
        "kind": "chat", "status": "queued", "parent": "coordinator", "reported_at": 0,
        "pooled": true,
    });
    directory
        .pooled
        .push(serde_json::from_value(pooled).unwrap());
    let seven = SpaceSelector::Number(7.into());
    let (machine, listed) = pooled_in(&directory, &seven).unwrap();
    assert_eq!(machine.name, "desk");
    assert_eq!(listed.space.id, SpaceId::from("waiting".to_owned()));
    let desk = MemberId::from("desk".to_owned());
    assert!(listed.away_from(&desk), "no machine runs a pooled space");
    assert!(pooled_in(&directory, &SpaceSelector::Number(2.into())).is_none());
}

#[test]
fn a_space_several_other_machines_list_is_refused() {
    let directory = directory();
    let nine = SpaceSelector::Number(9.into());
    let hub = MemberId::from("hub".to_owned());
    let refused = listed_elsewhere(&directory, &hub, &nine).unwrap_err();
    assert_eq!(Reason::of(&refused), Some(Reason::NotFound));
}

#[test]
fn a_reported_status_too_large_for_a_frame_arrives_in_frames_that_fit() {
    let mut listed = directory().spaces.remove(0);
    let long = "x".repeat(shoal_protocol::protocol::MAX_FRAME);
    listed.space.name = serde_json::from_value(json!(long)).unwrap();
    let machine = directory().machines.remove(0);
    let reported = Body::ReportedStatus(Box::new(ReportedStatus {
        space: listed,
        machine,
        pooled: false,
    }));
    let frames = frames(reported).unwrap();
    assert!(frames.len() > 1, "the status fits one frame");
    for frame in &frames {
        let written = shoal_protocol::protocol::frame(frame);
        assert!(written.is_ok(), "{written:?}");
    }
}

#[test]
fn an_edit_follows_the_grant_by_id_until_the_first_report() {
    use shoal_protocol::hub::directory::Claimed;
    use shoal_protocol::protocol::SpaceChange;
    let mut directory = directory();
    let task = shoal_protocol::test_support::pooled_task("claimed", 7, "desk", (None, 0));
    let selector = SpaceSelector::Number(task.number);
    directory.pooled.push(task.listed(
        &"desk".to_owned().into(),
        shoal_protocol::time::UnixTime::EPOCH,
    ));
    assert!(edit_owner(&directory, &selector).is_none());
    directory.claimed.push(Claimed {
        machine: "laptop".to_owned().into(),
        space: task.space.clone(),
        number: None,
    });
    let (owner, id) = edit_owner(&directory, &selector).unwrap();
    assert_eq!(owner.id.as_str(), "laptop");
    assert_eq!(id, &task.space);

    directory.pooled.clear();
    directory.claimed[0].number = Some(task.number);
    let (owner, id) = edit_owner(&directory, &selector).unwrap();
    let change = SpaceChange {
        add_blocker: vec!["s3".into()],
        ..Default::default()
    };
    let operation = Operation::Space(SpaceMethod::SetSpace {
        space: selector.clone(),
        change: change.clone(),
    });
    let request = Forwarded {
        caller: vouched("coordinator", false),
        method: serde_json::to_value(operation).unwrap(),
        summary: "edit".into(),
        space: None,
        unheard: false,
    };
    let Routed::To(passed) = to_claimant(owner, id, &selector, request).unwrap() else {
        panic!("expected a routed edit")
    };
    assert!(!passed.machine.connected);
    assert_eq!(passed.machine.id.as_str(), "laptop");
    assert!(matches!(passed.delivery, Delivery::Now));
    assert_eq!(passed.request.space.as_ref(), Some(id));
    let Operation::Space(SpaceMethod::SetSpace {
        space,
        change: sent,
    }) = serde_json::from_value(passed.request.method).unwrap()
    else {
        panic!("expected set")
    };
    assert_eq!(space, SpaceSelector::id(id));
    assert_eq!(sent, change);
}
