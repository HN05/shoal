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

fn sent_to(args: &[&str], attached: bool) -> Result<Sending> {
    let given = Given {
        body_file: false,
        in_chat: false,
        attached,
        wake: false,
    };
    let args = args.iter().map(|arg| (*arg).to_owned()).collect();
    sending(args, &PostArgs::default(), given)
}

#[test]
fn an_issue_pr_or_review_comment_first_takes_a_comment() {
    for to in ["i42", "pr42", "pr42/post5"] {
        let sending = sent_to(&[to, "Rebased"], false).unwrap();
        assert!(
            matches!(&sending, Sending::Comment { text: Some(text), .. } if text == "Rebased"),
            "{to}"
        );
    }
    let thread = sent_to(&["t2", "Use 8080"], false).unwrap();
    assert!(matches!(thread, Sending::Post { .. }));
}

#[test]
fn files_alone_go_to_the_conversation_a_lone_argument_names() {
    let files = sent_to(&["pr42"], true).unwrap();
    assert!(matches!(files, Sending::Comment { text: None, .. }));
    let files = sent_to(&["t2"], true).unwrap();
    assert!(matches!(files, Sending::Post { text: None, .. }));
    let files = sent_to(&["s4"], true).unwrap();
    assert!(matches!(
        files,
        Sending::Alert {
            to: Some(_),
            text: None
        }
    ));
    let text = sent_to(&["Done"], true).unwrap();
    assert!(matches!(
        text,
        Sending::Alert {
            to: None,
            text: Some(_)
        }
    ));
}

#[test]
fn comments_refuse_what_only_alerts_and_shoal_threads_take() {
    let refused = |args: &[&str], attached| {
        let Err(error) = sent_to(args, attached) else {
            panic!("{args:?} was not refused");
        };
        error.to_string()
    };
    let files = refused(&["pr42/post5", "Fixed"], true);
    assert!(files.contains("no files"), "{files}");
    let thread_post = refused(&["t2/post3", "Yes"], false);
    assert!(thread_post.contains("shoal send t2"), "{thread_post}");
    let options = PostArgs {
        choices: vec!["Yes".into()],
        ..PostArgs::default()
    };
    let given = Given {
        body_file: false,
        in_chat: false,
        attached: false,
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
            wake: true,
        };
        let args = args.iter().map(|arg| (*arg).to_owned()).collect();
        sending(args, &PostArgs::default(), given)
    };
    assert!(matches!(
        waking(&["Rebase"]).unwrap(),
        Sending::Alert { .. }
    ));
    for refused in [&["t2", "Yes"][..], &["pr42", "Rebased"]] {
        let Err(error) = waking(refused) else {
            panic!("{refused:?} took --wake");
        };
        assert!(error.to_string().contains("--wake"), "{error}");
    }
}

#[test]
fn a_sent_alert_groups_the_agents_it_wakes_apart_from_those_it_waits_for() {
    let space = |number: u32, wakes: bool| ReachedSpace {
        space: shoal_protocol::alerts::Recipient {
            number: shoal_ids::space_ids::SpaceNumber::new(number),
            id: format!("space-{number}").into(),
            name: format!("space {number}").into(),
        },
        worktree: true,
        wakes,
    };
    let reached = Reached {
        now: vec![space(1, true), space(2, false)],
        on_start: vec![space(3, true)],
        ..Reached::default()
    };
    let groups: Vec<(&str, Vec<u32>)> = reached_groups(&reached)
        .into_iter()
        .filter(|(_, spaces)| !spaces.is_empty())
        .map(|(heading, spaces)| {
            let numbers = spaces
                .iter()
                .map(|space| space.space.number.get())
                .collect();
            (heading, numbers)
        })
        .collect();
    assert_eq!(
        groups,
        [
            ("Wakes the agent in:", vec![1]),
            ("Waits for the agent's next activity in:", vec![2]),
            ("Queued to wake the agent when it runs in:", vec![3]),
        ]
    );
}
