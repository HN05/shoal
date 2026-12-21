use super::*;
use crate::cli::args::items::WatchArgs;
use crate::cli::args::{
    coordination::{CoordinationCommand, SendArgs},
    internal::{InternalCommand, WakeArgs},
    items::ItemsCommand,
};

#[test]
fn bare_repo_opens_the_repository_menu() {
    let cli = <Cli as clap::Parser>::try_parse_from(["shoal", "repo"]).unwrap();
    assert_eq!(menu_path(cli.command.as_ref()), Some(&["repo"][..]));
    let cli = <Cli as clap::Parser>::try_parse_from(["shoal", "repo", "ls"]).unwrap();
    assert_eq!(menu_path(cli.command.as_ref()), None);
}

#[test]
fn watch_refuses_a_timeout_its_client_deadline_would_expire() {
    let parse = |timeout: &str| {
        <Cli as clap::Parser>::try_parse_from(["shoal", "watch", "--timeout", timeout])
    };
    assert!(parse("60").is_ok());
    // The client's own deadline would otherwise turn an invalid timeout into
    // an expired wait.
    for invalid in ["0", "3601"] {
        assert!(parse(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn a_resumed_watch_names_its_space_or_an_earlier_releases_workspace() {
    let parse = |arguments: &[&str]| {
        let cli = <Cli as clap::Parser>::try_parse_from(
            ["shoal", "watch", "pr"].iter().chain(arguments),
        )?;
        let Command::Items(ItemsCommand::Watch(WatchArgs {
            resume,
            items,
            handed_over,
            ..
        })) = cli.command.unwrap()
        else {
            panic!("expected watch command");
        };
        assert!(resume);
        Ok::<_, clap::Error>((items.space, handed_over))
    };
    assert!(parse(&["--resume"]).is_err());
    assert_eq!(
        parse(&["--resume", "--space", "5"]).unwrap(),
        (Some("5".parse().unwrap()), None)
    );
    // The wait of an earlier release hands itself over this way.
    assert_eq!(
        parse(&["--resume", "--workspace", "5"]).unwrap(),
        (None, Some("5".into()))
    );
    assert!(parse(&["--resume", "--workspace", "5", "--space", "other"]).is_err());
}

#[test]
fn an_earlier_releases_review_watch_hands_over_its_workspace_unchanged() {
    let cli =
        <Cli as clap::Parser>::try_parse_from(["shoal", "watch", "review7", "--workspace", "5"])
            .unwrap();
    let Some(Command::Items(ItemsCommand::Watch(WatchArgs {
        items,
        handed_over,
        resume,
        ..
    }))) = cli.command
    else {
        panic!("expected watch command");
    };
    assert!(items.review() == Some(shoal_selectors::Selector::parse("review7").ok()) && !resume);
    assert_eq!(handed_over, Some("5".into()));
}

#[test]
fn an_answer_names_an_action_and_values_that_start_with_a_hyphen() {
    let arguments = [
        "shoal", "send", "2", "--action", "-confirm", "--value", "-key=-1",
    ];
    let cli = <Cli as clap::Parser>::try_parse_from(arguments).unwrap();
    let Some(Command::Coordination(CoordinationCommand::Send(SendArgs { post, .. }))) = cli.command
    else {
        panic!("expected send");
    };
    assert_eq!(post.action.as_deref(), Some("-confirm"));
    assert_eq!(post.values, [("-key".to_owned(), "-1".to_owned())]);
}

#[test]
fn send_posts_in_a_thread_or_alerts_the_spaces_that_lead_and_else_sends_up() {
    use crate::cli::commands::send::{Given, Sending, sending};
    let parse = |arguments: &[&str]| {
        let arguments = ["shoal", "send"].iter().chain(arguments);
        let cli = <Cli as clap::Parser>::try_parse_from(arguments).unwrap();
        let Some(Command::Coordination(CoordinationCommand::Send(SendArgs {
            args,
            body_file,
            in_chat,
            attach,
            wake,
            post,
            ..
        }))) = cli.command
        else {
            panic!("expected send");
        };
        let given = Given {
            body_file: body_file.is_some(),
            in_chat,
            attached: !attach.is_empty(),
            wake,
        };
        sending(args, &post, given)
    };
    let post = |sending: Sending| match sending {
        Sending::Post { thread, text } => Some((thread.to_string(), text)),
        _ => None,
    };
    let thread =
        |number: &str, text: Option<&str>| Some((number.to_owned(), text.map(str::to_owned)));
    assert_eq!(
        post(parse(&["s3/t2", "SQLite"]).unwrap()),
        thread("s3/t2", Some("SQLite"))
    );
    assert_eq!(
        post(parse(&["t2", "--action", "1"]).unwrap()),
        thread("t2", None)
    );
    assert_eq!(
        post(parse(&["t2", "--body-file", "a.md"]).unwrap()),
        thread("t2", None)
    );
    // A thread, a post, an issue and a PR all take a number, so it needs its prefix.
    let bare = parse(&["2", "--action", "1"]).err().unwrap().to_string();
    assert!(bare.contains("t2"), "{bare}");
    // One argument alone is an alert's text, even a number.
    let up =
        |sending| matches!(sending, Sending::Alert { to: None, text: Some(text) } if text == "2");
    assert!(up(parse(&["2"]).unwrap()));
    assert!(matches!(
        parse(&["--body-file", "a.md"]).unwrap(),
        Sending::Alert {
            to: None,
            text: None
        }
    ));
    // A space or a set first takes the alert, and a post's options need a
    // thread.
    let alert_to = |sending| match sending {
        Sending::Alert { to: Some(to), .. } | Sending::AlertInChat(Some(to)) => {
            Some(to.to_string())
        }
        _ => None,
    };
    assert_eq!(
        alert_to(parse(&["s4", "Rebase"]).unwrap()),
        Some("s4".into())
    );
    assert_eq!(
        alert_to(parse(&["r12/s", "Rebase"]).unwrap()),
        Some("r12/s".into())
    );
    assert_eq!(
        alert_to(parse(&["s4", "--attach", "a.png"]).unwrap()),
        Some("s4".into())
    );
    assert!(parse(&["--wait"]).is_err());
    assert!(parse(&["s4", "Which?", "--choice", "A"]).is_err());
    // From the chat, the turn's final message is a thread's post or else an
    // alert, which takes spaces and files.
    assert!(matches!(
        parse(&["s3/t2", "--in-chat"]).unwrap(),
        Sending::PostInChat(thread) if thread.to_string() == "s3/t2"
    ));
    assert!(matches!(
        parse(&["--in-chat"]).unwrap(),
        Sending::AlertInChat(None)
    ));
    assert_eq!(
        alert_to(parse(&["m1/s", "--in-chat", "--attach", "a.png"]).unwrap()),
        Some("m1/s".into())
    );
    assert!(parse(&["s3/t2", "--in-chat", "--attach", "a.png"]).is_err());
    assert!(parse(&["Rebase", "--in-chat"]).is_err());
    assert!(parse(&["pr42", "--in-chat"]).is_err());
}

#[test]
fn send_refuses_options_that_do_not_combine() {
    let parse = |arguments: &[&str]| {
        let arguments = ["shoal", "send"].iter().chain(arguments);
        <Cli as clap::Parser>::try_parse_from(arguments).map(drop)
    };
    assert!(parse(&["s3/t2", "SQLite", "--space", "4"]).is_err());
    assert!(parse(&["--in-chat", "--body-file", "a.md"]).is_err());
}

#[test]
fn a_resumed_wake_names_its_space_or_an_earlier_releases_workspace() {
    let parse = |arguments: &[&str]| {
        let arguments = ["shoal", "internal", "wake", "--agent", "7"]
            .iter()
            .chain(arguments);
        let cli = <Cli as clap::Parser>::try_parse_from(arguments)?;
        let Some(Command::Internal {
            command:
                InternalCommand::Wake(WakeArgs {
                    agent,
                    space,
                    handed_over,
                    resume,
                }),
        }) = cli.command
        else {
            panic!("expected the wake hook");
        };
        assert_eq!(agent, 7);
        assert!(resume);
        Ok::<_, clap::Error>((space, handed_over))
    };
    assert_eq!(
        parse(&["--space", "5", "--resume"]).unwrap(),
        (Some("5".into()), None)
    );
    // The wake hook of an earlier release hands its wait over this way.
    assert_eq!(
        parse(&["--workspace", "5", "--resume"]).unwrap(),
        (None, Some("5".into()))
    );
    assert!(parse(&["--workspace", "5"]).is_err());
}
