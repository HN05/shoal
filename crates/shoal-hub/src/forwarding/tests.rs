use serde_json::json;
use shoal_ids::space_ids::SpaceId;

use super::*;

fn frame(body: Body) -> serde_json::Value {
    serde_json::to_value(Response::new(1, body)).unwrap()
}

#[test]
fn a_paged_answer_from_another_machine_arrives_whole() {
    let hold = |name: &str| -> shoal_protocol::model::SpaceHold {
        serde_json::from_value(json!({
            "space_id": "w1", "name": name, "reason": null, "created_at": 0, "placed_by": "user",
        }))
        .unwrap()
    };
    let frames = vec![
        frame(Body::Holds(vec![hold("first")])),
        frame(Body::Keepalive),
        frame(Body::Holds(vec![hold("second")])),
        frame(Body::Ok),
    ];
    let Body::Holds(holds) = answered_body(frames).unwrap() else {
        panic!("the pages are not joined");
    };
    let names: Vec<_> = holds.iter().map(|hold| hold.name.as_str()).collect();
    assert_eq!(names, ["first", "second"]);
}

#[test]
fn an_answer_too_large_for_pages_arrives_whole_from_its_pieces() {
    let text = "x".repeat(shoal_protocol::protocol::MAX_FRAME);
    let frames = Response::new(1, Body::TrackedConfig(text.clone()))
        .frames()
        .unwrap();
    assert!(frames.len() > 1, "the answer fits one frame");
    let frames = (frames.into_iter())
        .map(|response| serde_json::to_value(response).unwrap())
        .collect();
    let Body::TrackedConfig(answered) = answered_body(frames).unwrap() else {
        panic!("the pieces are not joined");
    };
    assert_eq!(answered, text);
}

#[test]
fn a_listing_whose_page_came_in_pieces_arrives_whole() {
    let big = "x".repeat(shoal_protocol::protocol::MAX_FRAME);
    let pages = [
        Body::ApiResponse(vec!["small".to_owned()]),
        Body::ApiResponse(vec![big.clone()]),
        Body::ApiResponse(vec!["last".to_owned()]),
    ];
    let mut frames: Vec<serde_json::Value> = Vec::new();
    for page in pages {
        let sent = Response::new(1, page).frames().unwrap();
        frames.extend(
            sent.into_iter()
                .map(|frame| serde_json::to_value(frame).unwrap()),
        );
    }
    frames.push(frame(Body::Ok));
    let Body::ApiResponse(listed) = answered_body(frames).unwrap() else {
        panic!("the pages are not joined");
    };
    assert_eq!(listed, ["small".to_owned(), big, "last".to_owned()]);
}

#[test]
fn a_single_answer_from_another_machine_stays_as_sent() {
    assert!(matches!(answered_body(vec![frame(Body::Ok)]), Ok(Body::Ok)));
}

#[tokio::test]
async fn a_request_told_while_the_hub_cannot_be_reached_waits_in_the_outbox() {
    use shoal_protocol::{protocol::ThreadMethod, threads::CloseCause};
    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, shoal_core::config::Config::default()).await;
    let laptop: Member = serde_json::from_value(json!({
        "id": "laptop", "number": 1, "kind": "machine", "name": "laptop", "version": null,
        "joined_at": 1, "last_seen": null, "connected": false, "hub": false,
    }))
    .unwrap();
    let closed = Operation::Thread(ThreadMethod::CloseOpened {
        opener: SpaceId::from("writer".to_owned()),
        cause: CloseCause::Removal,
    });
    let daemon = crate::stand_in::StandIn::default();
    hub.tell_machine(&daemon, &laptop, closed).await.unwrap();
    let kept = crate::telling::first_outbox(&hub.store.state());
    let Some((
        _,
        Ok(Call::Forward {
            machine,
            request,
            delivery,
        }),
    )) = kept
    else {
        panic!("the outbox kept {kept:?}");
    };
    assert_eq!((machine.as_str(), delivery), ("laptop", Delivery::Queued));
    assert_eq!(
        request.method["close_opened"]["opener"], "writer",
        "{request:?}"
    );
    assert!(request.unheard, "the user hears nothing of it: {request:?}");
}

#[test]
fn a_client_s_start_passed_on_names_no_source_of_its_own() {
    use shoal_protocol::launches::{Carried, Launch, LaunchSource};
    use shoal_protocol::protocol::LaunchMethod;

    let start = |source| {
        let launch = Box::new(Launch {
            forwarded: Some(Carried {
                source,
                ..Carried::default()
            }),
            ..Launch::default()
        });
        serde_json::to_value(Operation::Launch(LaunchMethod::Launch { launch })).unwrap()
    };
    let named = Some(LaunchSource::Trigger {
        name: "nightly".into(),
        firing: "nightly-firing".into(),
    });
    let refused = without_caller_machine(start(named), |_| None).unwrap_err();
    assert!(
        refused.to_string().contains("only another joined machine"),
        "{refused:#}"
    );
    without_caller_machine(start(None), |_| None).unwrap();
}

#[test]
fn a_forwarded_edit_names_a_local_queued_agent_by_its_space() {
    use shoal_protocol::protocol::{SpaceChange, SpaceMethod};
    let operation = Operation::Space(SpaceMethod::SetSpace {
        space: SpaceSelector::Number(7.into()),
        change: SpaceChange {
            add_blocker: vec!["entry".into(), "i3".into()],
            remove_blocker: vec!["entry".into()],
            ..Default::default()
        },
    });
    let space = SpaceId::generate();
    let sent = without_caller_machine(serde_json::to_value(operation).unwrap(), |id| {
        (id == "entry").then(|| space.clone())
    })
    .unwrap();
    let Operation::Space(SpaceMethod::SetSpace { change, .. }) =
        serde_json::from_value(sent).unwrap()
    else {
        panic!("expected set")
    };
    assert_eq!(change.add_blocker, [space.as_str(), "i3"]);
    assert_eq!(change.remove_blocker, [space.as_str()]);
}
