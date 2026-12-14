use super::*;
use crate::cli::args::space_arg::SpaceArg;
use clap::Parser;
use shoal_protocol::priority::Priority;

#[derive(Parser)]
struct Command {
    #[command(flatten)]
    args: SetArgs,
}

fn parse(args: &[&str]) -> Result<SetArgs> {
    Ok(Command::try_parse_from(["set"].iter().chain(args))?.args)
}

#[test]
fn a_name_and_priority_share_one_target() -> Result<()> {
    let args = parse(&[
        "s119",
        "--name",
        "Fix admission",
        "--priority",
        "urgent",
        "--recursive",
    ])?;
    assert_eq!(args.space, Some(SpaceArg::parse("s119")?));
    assert_eq!(args.name.unwrap(), "Fix admission");
    assert_eq!(args.priority, Some(Priority::URGENT));
    assert!(args.recursive);
    Ok(())
}

#[test]
fn a_name_request_accepts_a_space_or_an_item() -> Result<()> {
    const PR: &str = "https://git.example.com/owner/repo/pulls/21";
    for (args, target) in [
        (vec!["--request-name", "s3"], "s3"),
        (vec!["--request-name", "--pr", PR], PR),
    ] {
        let args = parse(&args)?;
        assert!(args.request_name);
        assert_eq!(args.by_item.or(args.space)?, Some(SpaceArg::parse(target)?));
    }
    Ok(())
}

#[test]
fn a_name_request_conflicts_with_a_name_and_recursion_needs_priority() {
    for args in [
        &["--name", "Fix admission", "--request-name"][..],
        &["--name", "Fix admission", "--recursive"],
        &["--priority", "101"],
    ] {
        assert!(parse(args).is_err(), "{args:?}");
    }
}

#[test]
fn confirmation_names_the_space_and_only_the_requested_edits() {
    let mut edit = SpaceEdit {
        id: "work".into(),
        number: 7.into(),
        name: "Fix admission".into(),
        previous_name: Some("queue".into()),
        priority: None,
    };
    let renamed = message(&edit);
    assert!(renamed.contains("s7 queue to Fix admission"), "{renamed}");
    assert!(!renamed.contains("priority"), "{renamed}");

    edit.priority = Some(Priority::URGENT);
    let both = message(&edit);
    assert!(
        both.contains("queue to Fix admission") && both.contains("priority to urgent"),
        "{both}"
    );

    edit.previous_name = None;
    let priority = message(&edit);
    assert!(
        priority.contains("priority for s7 Fix admission to urgent"),
        "{priority}"
    );
}
