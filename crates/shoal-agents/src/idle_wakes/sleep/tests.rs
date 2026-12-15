use super::*;

#[test]
fn undo_checks_the_backlog_only_once_and_preserves_ordinary_wakes() {
    assert_eq!(
        release(Some(Sleep::Manual), None, true).unwrap(),
        Release::CheckUpdates
    );
    assert_eq!(release(None, None, false).unwrap(), Release::None);
    assert_eq!(release(None, None, true).unwrap(), Release::Wake);
    for mode in [Sleep::Turn, Sleep::Permanent] {
        assert_eq!(release(Some(mode), None, false).unwrap(), Release::Wake);
        assert!(release(Some(Sleep::Manual), Some(mode), false).is_err());
    }
}
