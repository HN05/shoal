use super::*;

fn last_session(session: Option<&str>) -> LastSession {
    LastSession {
        narrowing: Default::default(),
        mode: "worker".into(),
        model: Default::default(),
        execution: "e1".into(),
        agent: "acp".into(),
        session: session.map(Into::into),
        moved: false,
        copied: None,
        origin: None,
        stop: None,
        turn: None,
        converted: false,
        handoff: None,
        restart: None,
    }
}

#[test]
fn a_session_that_saved_no_id_starts_anew_told_the_handoff() {
    let handoff = Some("cargo test stopped");
    let (opening, origin) = resumed_opening(&last_session(None), handoff, None);
    assert_eq!(origin, SessionOrigin::New);
    assert!(
        matches!(&opening, Opening::Anew { note: Some(note), .. } if note == "cargo test stopped"),
        "the opening does not carry the handoff"
    );
}

#[test]
fn a_saved_session_resumes_told_the_handoff() {
    let handoff = Some("cargo test stopped");
    let (opening, origin) = resumed_opening(&last_session(Some("s1")), handoff, None);
    assert_eq!(origin, SessionOrigin::Resume("s1".into()));
    assert!(
        matches!(&opening, Opening::Resumed { message: Some(message), .. } if message.contains("cargo test stopped")),
        "the opening does not carry the handoff"
    );
}
