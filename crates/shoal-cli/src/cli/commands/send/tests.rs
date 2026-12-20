use super::*;

#[test]
fn attachments_are_checked_before_sending() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("crash.log");
    std::fs::write(&file, "panic").unwrap();
    let given = |path: &std::path::Path, title: &str| format!("{}{title}", path.display());
    assert_eq!(
        attachments(&[given(&file, ""), given(&file, "#Crash log ")]).unwrap(),
        [
            NewFile {
                path: file.clone(),
                title: None,
            },
            NewFile {
                path: file.clone(),
                title: Some("Crash log".into()),
            },
        ]
    );
    for refused in [
        given(dir.path(), ""),
        given(&dir.path().join("missing.png"), ""),
        given(&file, "#Crash\u{7}log"),
    ] {
        assert!(
            attachments(std::slice::from_ref(&refused)).is_err(),
            "{refused}"
        );
    }
}

#[test]
fn files_alone_may_be_the_message() {
    assert_eq!(message_text(None, None, true).unwrap(), "");
    assert_eq!(
        message_text(Some("Look".into()), None, true).unwrap(),
        "Look"
    );
    assert!(message_text(None, None, false).is_err());
}

fn sent_to(args: &[&str], attached: bool, recipients: bool) -> Result<Sending> {
    let given = Given {
        body_file: false,
        in_chat: false,
        attached,
        recipients,
        wake: false,
    };
    let args = args.iter().map(|arg| (*arg).to_owned()).collect();
    sending(args, &PostArgs::default(), given)
}

#[test]
fn an_issue_pr_or_review_comment_first_takes_a_comment() {
    for to in ["i42", "pr42", "pr42/post5"] {
        let sending = sent_to(&[to, "Rebased"], false, false).unwrap();
        assert!(
            matches!(&sending, Sending::Comment { text: Some(text), .. } if text == "Rebased"),
            "{to}"
        );
    }
    let thread = sent_to(&["t2", "Use 8080"], false, false).unwrap();
    assert!(matches!(thread, Sending::Post { .. }));
}

#[test]
fn files_alone_go_to_the_conversation_a_lone_argument_names() {
    let files = sent_to(&["pr42"], true, false).unwrap();
    assert!(matches!(files, Sending::Comment { text: None, .. }));
    let files = sent_to(&["t2"], true, false).unwrap();
    assert!(matches!(files, Sending::Post { text: None, .. }));
    for alert in [
        sent_to(&["Done"], true, false),
        sent_to(&["pr42"], true, true),
    ] {
        assert!(matches!(alert.unwrap(), Sending::Alert(Some(_))));
    }
}

#[test]
fn comments_refuse_what_only_alerts_and_shoal_threads_take() {
    let refused = |args: &[&str], attached, recipients| {
        let Err(error) = sent_to(args, attached, recipients) else {
            panic!("{args:?} was not refused");
        };
        error.to_string()
    };
    let recipients = refused(&["pr42", "Rebased"], false, true);
    assert!(recipients.contains("--space"), "{recipients}");
    let files = refused(&["pr42/post5", "Fixed"], true, false);
    assert!(files.contains("no files"), "{files}");
    let thread_post = refused(&["t2/post3", "Yes"], false, false);
    assert!(thread_post.contains("shoal send t2"), "{thread_post}");
    let options = PostArgs {
        choices: vec!["Yes".into()],
        ..PostArgs::default()
    };
    let given = Given {
        body_file: false,
        in_chat: false,
        attached: false,
        recipients: false,
        wake: false,
    };
    let args = vec!["pr42".to_owned(), "Which?".to_owned()];
    let Err(error) = sending(args, &options, given) else {
        panic!("a choice on a PR comment was not refused");
    };
    assert!(error.to_string().contains("only a Shoal thread"), "{error}");
}

#[test]
fn only_an_alert_takes_wake() {
    let waking = |args: &[&str]| {
        let given = Given {
            body_file: false,
            in_chat: false,
            attached: false,
            recipients: false,
            wake: true,
        };
        let args = args.iter().map(|arg| (*arg).to_owned()).collect();
        sending(args, &PostArgs::default(), given)
    };
    assert!(matches!(waking(&["Rebase"]).unwrap(), Sending::Alert(_)));
    for refused in [&["t2", "Yes"][..], &["pr42", "Rebased"]] {
        let Err(error) = waking(refused) else {
            panic!("{refused:?} took --wake");
        };
        assert!(error.to_string().contains("--wake"), "{error}");
    }
}
