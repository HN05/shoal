use super::*;

#[test]
fn undo_checks_the_backlog_only_once_and_preserves_ordinary_wakes() {
    let number = SpaceNumber::new(12);
    assert_eq!(
        release(number, Some(Sleep::Manual), None, true).unwrap(),
        Release::CheckUpdates
    );
    assert_eq!(release(number, None, None, false).unwrap(), Release::None);
    assert_eq!(release(number, None, None, true).unwrap(), Release::Wake);
    for mode in [Sleep::Turn, Sleep::Permanent] {
        assert_eq!(
            release(number, Some(mode), None, false).unwrap(),
            Release::Wake
        );
        let error = release(number, Some(Sleep::Manual), Some(mode), false)
            .unwrap_err()
            .to_string();
        assert!(error.contains("shoal sleep s12 --undo"), "{error}");
    }
}
