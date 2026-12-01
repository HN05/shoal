use super::*;

#[test]
fn a_saved_session_without_its_transcript_restores_from_the_first_launch() {
    let session = AgentSessionId::from("s1");
    assert_eq!(
        RestoreFrom::of(Some(&session), Some(false)),
        RestoreFrom::FirstLaunch
    );
    assert_eq!(
        RestoreFrom::of(Some(&session), Some(true)),
        RestoreFrom::Saved
    );
}

#[test]
fn a_restore_that_cannot_tell_keeps_the_saved_session() {
    let session = AgentSessionId::from("s1");
    // Shoal cannot find the files of every tool; only a lookup that found
    // nothing starts anew.
    assert_eq!(RestoreFrom::of(Some(&session), None), RestoreFrom::Saved);
    // Without a saved session there is no transcript to miss.
    assert_eq!(RestoreFrom::of(None, Some(false)), RestoreFrom::Saved);
}
