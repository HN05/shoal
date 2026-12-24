use super::*;
use shoal_core::test_support::stalls::guard;

#[test]
fn an_armed_link_leaves_a_failed_write_to_its_reader() {
    let failed = || Err(anyhow!("broken pipe"));
    assert!(surfaced(failed(), true).is_ok());
    assert!(surfaced(failed(), false).is_err());
}

#[test]
fn a_frame_too_large_reaches_its_caller_whatever_the_link() {
    let too_large = || Err(protocol::FrameTooLarge { bytes: 1 << 17 }.into());
    assert!(surfaced(too_large(), true).is_err());
    assert!(surfaced(too_large(), false).is_err());
}

#[tokio::test]
async fn a_renumbering_names_the_space_from_the_next_control_on() {
    let (wrapper, mut daemon) = tokio::net::UnixStream::pair().unwrap();
    let (reader, writer) = wrapper.into_split();
    let mut link = Link::new(BufReader::new(reader), writer);
    let launched = SpaceNumber::new(3);
    link.allow_reattach(&Paths::for_test("/nonexistent"), reattach(launched));
    let renumbered = Control::Renumbered {
        number: SpaceNumber::new(9),
    };
    protocol::write(&mut daemon, &renumbered).await.unwrap();
    protocol::write(&mut daemon, &Control::CommandKept)
        .await
        .unwrap();
    assert_eq!(link.space_number(launched), launched);
    let received = guard("the next control", link.recv()).await.unwrap();
    assert!(
        matches!(received, Received::Control(Control::CommandKept)),
        "{received:?}"
    );
    assert_eq!(link.space_number(launched), SpaceNumber::new(9));
    let reattach = link.reattach.as_ref().expect("the link reattaches");
    assert_eq!(reattach.request.space_number, Some(SpaceNumber::new(9)));
}

#[tokio::test]
async fn a_turn_cancel_goes_aside_and_is_counted() {
    let (wrapper, mut daemon) = tokio::net::UnixStream::pair().unwrap();
    let (reader, writer) = wrapper.into_split();
    let mut link = Link::new(BufReader::new(reader), writer);
    let mut cancels = link.turn_cancels();
    protocol::write(&mut daemon, &Control::CancelTurn)
        .await
        .unwrap();
    protocol::write(&mut daemon, &Control::CommandKept)
        .await
        .unwrap();
    let received = guard("the next control", link.recv()).await.unwrap();
    assert!(
        matches!(received, Received::Control(Control::CommandKept)),
        "{received:?}"
    );
    assert!(cancels.has_changed().unwrap());
    assert_eq!(*cancels.borrow_and_update(), 1);
}

fn reattach(number: SpaceNumber) -> Reattach {
    Reattach {
        execution: shoal_ids::execution_ids::ExecutionId::generate(),
        wrapper: crate::process::identity::capture(std::process::id())
            .unwrap()
            .unwrap(),
        child: None,
        group_id: 0,
        scope_token: shoal_protocol::scope_tokens::ScopeToken::from("token"),
        agent: None,
        model: Default::default(),
        mode: None,
        narrowing: Default::default(),
        recover: false,
        running_ms: 0,
        awaiting_restore: None,
        between_runs: false,
        reports_status: false,
        space_number: Some(number),
    }
}
