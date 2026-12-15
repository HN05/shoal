use super::*;

#[test]
fn an_unresolved_error_alerts_once_and_alerts_again_after_a_fix() {
    let reported = Reported::default();
    let file = PathBuf::from("shared.toml");
    let mut error = Diagnostic {
        file: file.clone(),
        setting: vec!["sleep".into(), "enabled".into()],
        line: Some(2),
        column: Some(11),
        reason: "expected a boolean".into(),
    };
    assert_eq!(
        reported.changed([file.clone()], &[error.clone()]),
        [error.clone()]
    );
    error.line = Some(4);
    assert!(
        reported
            .changed([file.clone()], &[error.clone()])
            .is_empty()
    );
    assert!(reported.changed(["other.toml".into()], &[]).is_empty());
    assert!(
        reported
            .changed([file.clone()], &[error.clone()])
            .is_empty()
    );
    assert!(reported.changed([file.clone()], &[]).is_empty());
    assert_eq!(reported.changed([file], &[error.clone()]), [error]);
}

#[test]
fn a_new_error_does_not_repeat_unchanged_errors() {
    let reported = Reported::default();
    let file = PathBuf::from("config.toml");
    let error = Diagnostic {
        file: file.clone(),
        setting: vec!["unknown".into()],
        line: None,
        column: None,
        reason: "unknown key".into(),
    };
    reported.changed([file.clone()], std::slice::from_ref(&error));
    let new = Diagnostic {
        setting: vec!["another".into()],
        ..error.clone()
    };
    assert_eq!(reported.changed([file], &[error, new.clone()]), [new]);
}
