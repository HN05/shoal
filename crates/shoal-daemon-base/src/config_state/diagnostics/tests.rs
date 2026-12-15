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
        source_excerpt: None,
    };
    assert_eq!(
        reported.changed([file.clone()], std::slice::from_ref(&error)),
        std::slice::from_ref(&error)
    );
    error.line = Some(4);
    assert!(
        reported
            .changed([file.clone()], std::slice::from_ref(&error))
            .is_empty()
    );
    assert!(reported.changed(["other.toml".into()], &[]).is_empty());
    assert!(
        reported
            .changed([file.clone()], std::slice::from_ref(&error))
            .is_empty()
    );
    assert!(reported.changed([file.clone()], &[]).is_empty());
    assert_eq!(
        reported.changed([file], std::slice::from_ref(&error)),
        [error]
    );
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
        source_excerpt: None,
    };
    reported.changed([file.clone()], std::slice::from_ref(&error));
    let new = Diagnostic {
        setting: vec!["another".into()],
        ..error.clone()
    };
    assert_eq!(reported.changed([file], &[error, new.clone()]), [new]);
}

#[test]
fn file_errors_are_shared_across_workspaces_and_a_repair_clears_every_read() {
    let reported = Reported::default();
    let error = Diagnostic {
        file: "repo/.shoal/config.toml".into(),
        setting: vec!["sleep".into()],
        line: None,
        column: None,
        reason: "expected a table".into(),
        source_excerpt: None,
    };
    let reads = |workspace: &str| [PathBuf::from(workspace), PathBuf::from("repo/.shoal")];
    assert_eq!(
        reported.changed_files(reads("one"), std::slice::from_ref(&error)),
        std::slice::from_ref(&error)
    );
    assert!(
        reported
            .changed_files(reads("two"), std::slice::from_ref(&error))
            .is_empty()
    );
    assert!(reported.changed_files(reads("two"), &[]).is_empty());
    assert_eq!(
        reported.changed_files(reads("one"), std::slice::from_ref(&error)),
        [error]
    );
}
