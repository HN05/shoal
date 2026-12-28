use shoal_ids::space_ids::SpaceId;

use super::*;

fn frame(body: Body) -> serde_json::Value {
    serde_json::to_value(Response::new(1, body)).unwrap()
}

#[test]
fn a_paged_answer_from_another_machine_arrives_whole() {
    let frames = vec![
        frame(Body::ApiResponse(vec!["first".to_owned()])),
        frame(Body::Keepalive),
        frame(Body::ApiResponse(vec!["second".to_owned()])),
        frame(Body::Ok),
    ];
    let Body::ApiResponse(pages) = answered_body(frames).unwrap() else {
        panic!("the pages are not joined");
    };
    assert_eq!(pages, ["first", "second"]);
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
    let Operation::Space(SpaceMethod::SetSpace { change, .. }) = sent else {
        panic!("expected set")
    };
    assert_eq!(change.add_blocker, [space.as_str(), "i3"]);
    assert_eq!(change.remove_blocker, [space.as_str()]);
}

#[test]
fn an_unanswered_request_warns_against_repeating_it() {
    let id = "7e0c1a52-6f7b-4d1e-9a3c-2b8f4d6e1a90";
    let named = [
        ("s29", "shoal view s29,"),
        (id, "by its number in shoal list"),
    ];
    for (space, overview) in named {
        let space = SpaceSelector::parse(space).unwrap();
        let unanswered = session::Unanswered("the hub did not answer within 120s".into());
        let Some(Err(error)) = routed_reply(&space, Err(unanswered.into())) else {
            panic!("a request that may still act was tried another way");
        };
        assert_eq!(Reason::of(&error), Some(Reason::MachineUnreachable));
        let message = format!("{error:#}");
        assert!(message.contains("do not repeat it"), "{message}");
        assert!(
            message.contains("with neither, repeat it only if"),
            "{message}"
        );
        assert!(message.contains(overview), "{message}");
    }
}
