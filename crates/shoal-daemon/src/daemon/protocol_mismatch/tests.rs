use super::*;
use serde_json::json;

const NEWER: u32 = protocol::VERSION + 1;
const OLDER: u32 = protocol::VERSION - 1;

#[test]
fn a_newer_request_waits_only_for_a_restart_onto_a_replaced_executable() {
    assert_eq!(
        refusal(NEWER, true, Restart::OnceWorkAllows(vec![Work::Other])),
        Refusal::Restarting(vec![Work::Other])
    );
    assert_eq!(
        refusal(NEWER, true, Restart::Unneeded),
        Refusal::Stranded(Stranded::Service)
    );
    assert_eq!(
        refusal(NEWER, false, Restart::Unneeded),
        Refusal::Stranded(Stranded::Foreground)
    );
}

#[test]
fn a_newer_request_waits_for_the_rollout_that_holds_the_restart() {
    let refusal = refusal(NEWER, true, Restart::AtRolloutSwitch);
    assert_eq!(refusal, Refusal::HeldByRollout);
    match refusal.body(NEWER) {
        Body::Error { code, .. } => assert_eq!(code, ErrorCode::UpdateHeldByRollout),
        body => panic!("not an error: {body:?}"),
    }
}

#[test]
fn an_older_request_is_refused_whatever_the_daemon_restarts_onto() {
    assert_eq!(
        refusal(OLDER, true, Restart::OnceWorkAllows(Vec::new())),
        Refusal::Older
    );
    assert_eq!(refusal(OLDER, false, Restart::Unneeded), Refusal::Older);
}

#[test]
fn only_a_restart_onto_the_update_answers_as_updating() {
    let code = |refusal: Refusal| match refusal.body(NEWER) {
        Body::Error { code, .. } => code,
        body => panic!("not an error: {body:?}"),
    };
    assert_eq!(code(Refusal::Restarting(Vec::new())), ErrorCode::Updating);
    assert_eq!(code(Refusal::Older), ErrorCode::ProtocolMismatch);
    assert_eq!(
        code(Refusal::Stranded(Stranded::Service)),
        ErrorCode::ProtocolMismatch
    );
}

#[test]
fn a_request_that_waits_for_the_restart_hears_what_blocks_it_and_how_to_end_it() {
    let message = |blocking| match Refusal::Restarting(blocking).body(NEWER) {
        Body::Error { message, .. } => message,
        body => panic!("not an error: {body:?}"),
    };
    let blocked = message(vec![Work::Other]);
    assert!(
        blocked.contains("once this work ends: requests and background tasks;"),
        "{blocked}"
    );
    assert!(
        blocked.contains("`shoal daemon restart --force`"),
        "{blocked}"
    );
    let unknown = message(Vec::new());
    assert!(!unknown.contains("--force"), "{unknown}");
}

#[test]
fn an_older_request_is_not_told_to_restart_the_current_daemon() {
    let Body::Error { message, .. } = Refusal::Older.body(protocol::VERSION - 1) else {
        panic!("not an error");
    };
    assert!(message.contains("comes from an older Shoal"), "{message}");
    assert!(!message.contains("restart the daemon"), "{message}");
}

#[test]
fn a_stranded_daemon_names_what_brings_it_to_the_update() {
    let service = Stranded::Service.message(NEWER);
    assert!(service.contains("run `shoal daemon install`"), "{service}");
    assert!(
        service.contains(&format!("of protocol {NEWER}")),
        "{service}"
    );
    let foreground = Stranded::Foreground.message(NEWER);
    assert!(
        foreground.contains("restart it with the installed Shoal"),
        "{foreground}"
    );
}

#[test]
fn a_newer_request_of_an_unknown_method_is_refused_as_of_its_protocol() {
    let frame = json!({"protocol": NEWER, "id": 7, "method": {"type": "future_method"}});
    match read(Encoding::MessagePack, &packed(&frame)) {
        Ok(Frame::OtherProtocol { id, protocol }) => assert_eq!((id, protocol), (7, NEWER)),
        frame => panic!("not refused as of its protocol: {frame:?}"),
    }
}

#[test]
fn a_request_of_this_protocol_that_does_not_decode_is_invalid() {
    let frame =
        json!({"protocol": protocol::VERSION, "id": 7, "method": {"type": "future_method"}});
    assert!(read(Encoding::MessagePack, &packed(&frame)).is_err());
    assert!(read(Encoding::MessagePack, &packed(&json!({"id": 7}))).is_err());
}

#[test]
fn a_request_every_release_reads_decodes_whatever_its_protocol() {
    let exit = crate::protocol::ExitRequest {
        exit: crate::protocol::Exit::Restart,
        when: crate::protocol::ExitWhen::Now,
    };
    let mut request = Request::new(exit);
    request.protocol = NEWER;
    let frame = serde_json::to_value(&request).unwrap();
    assert!(
        matches!(
            read(Encoding::MessagePack, &packed(&frame)),
            Ok(Frame::Request(_))
        ),
        "{frame}"
    );
}

/// A hub link of a release whose request this daemon cannot read opens in
/// JSON, and is refused as of its protocol.
#[test]
fn a_request_in_json_reads_as_in_messagepack() {
    let frame = json!({"protocol": OLDER, "id": 7, "method": {"type": "past_method"}});
    let line = serde_json::to_vec(&frame).unwrap();
    match read(Encoding::Json, &line) {
        Ok(Frame::OtherProtocol { id, protocol }) => assert_eq!((id, protocol), (7, OLDER)),
        frame => panic!("not refused as of its protocol: {frame:?}"),
    }
}

fn packed(frame: &serde_json::Value) -> Vec<u8> {
    shoal_protocol::encoding::encode(frame).unwrap()
}

#[test]
fn the_user_hears_once_and_only_of_a_daemon_no_restart_updates() {
    let mismatches = Mismatches::new(None, true);
    assert_eq!(mismatches.alert(&Refusal::Older, OLDER), None);
    assert_eq!(
        mismatches.alert(&Refusal::Restarting(Vec::new()), NEWER),
        None
    );
    let stranded = Refusal::Stranded(Stranded::Service);
    assert_eq!(
        mismatches.alert(&stranded, NEWER),
        Some(Stranded::Service.message(NEWER))
    );
    assert_eq!(mismatches.alert(&stranded, NEWER), None);
}
