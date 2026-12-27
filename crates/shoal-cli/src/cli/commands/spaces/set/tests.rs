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
    assert_eq!(args.space, Some(SetTarget::Space(SpaceArg::parse("s119")?)));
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
        let given = match args.space {
            Some(SetTarget::Space(target)) => Some(target),
            Some(other) => panic!("{other:?}"),
            None => None,
        };
        assert_eq!(args.by_item.or(given)?, Some(SpaceArg::parse(target)?));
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

#[test]
fn a_replacement_takes_both_lists_and_one_reason_for_additions() -> Result<()> {
    let args = parse(&[
        "s119",
        "--remove-blocker",
        "i4626",
        "--add-blocker",
        "i4630",
    ])?;
    assert_eq!(args.remove_blocker, ["i4626"]);
    assert_eq!(args.add_blocker, ["i4630"]);
    let args = parse(&[
        "s90",
        "--add-blocker",
        "s91",
        "--reason",
        "Wait for the new prerequisite",
        "--add-blocker",
        "pr21",
        "--remove-blocker",
        "ci3",
        "--remove-blocker",
        "s4",
    ])?;
    assert_eq!(args.add_blocker, ["s91", "pr21"]);
    assert_eq!(args.remove_blocker, ["ci3", "s4"]);
    assert_eq!(
        args.reason.as_deref(),
        Some("Wait for the new prerequisite")
    );
    for invalid in [
        ["--reason", "alone"],
        ["--request-name", "--add-blocker=s1"],
        ["--request-name", "--remove-blocker=i1"],
    ] {
        assert!(parse(&invalid).is_err(), "{invalid:?}");
    }
    Ok(())
}

#[test]
fn label_edits_accept_multiple_strings_or_request_a_picker() -> Result<()> {
    let args = parse(&[
        "r12",
        "--add-label",
        "gpu=amd",
        "--add-label=gpu=nvidia",
        "--remove-label",
    ])?;
    assert_eq!(args.space, Some("r12".parse()?));
    assert_eq!(
        args.add_label,
        Some(vec!["gpu=amd".into(), "gpu=nvidia".into()])
    );
    assert_eq!(args.remove_label, Some(vec![]));
    assert!(parse(&["--request-name", "--add-label", "ios"]).is_err());
    Ok(())
}

#[test]
fn agent_tiers_parse_best_first_and_defaults_drop_them() -> Result<()> {
    let args = parse(&[
        "s12",
        "--agent-tier",
        "claude-work,codex",
        "--agent-tier",
        "sonnet",
        "--agent-switch",
        "harness",
        "--agent-avoid",
        "claude",
        "--agent-avoid",
        "gpt",
    ])?;
    let AgentSettingsChange::Set(settings) = agent_settings_change(&args) else {
        panic!("tiers and a switch set the space's agent settings");
    };
    let tiers = serde_json::to_string(&settings.tiers).unwrap();
    assert_eq!(tiers, r#"[["claude-work","codex"],"sonnet"]"#);
    assert_eq!(
        settings.switch,
        Some(shoal_protocol::agent_tiers::ProfileSwitch::Harness)
    );
    let avoid = serde_json::to_string(&settings.avoid).unwrap();
    assert_eq!(avoid, r#"["claude","gpt"]"#);
    let defaults = parse(&["s12", "--agent-defaults"])?;
    assert_eq!(
        agent_settings_change(&defaults),
        AgentSettingsChange::Defaults
    );
    assert!(parse(&["--agent-defaults", "--agent-tier", "codex"]).is_err());
    assert!(parse(&["--agent-defaults", "--agent-avoid", "claude"]).is_err());
    assert!(parse(&["--agent-tier", "Not An Agent"]).is_err());
    assert!(parse(&["--agent-avoid", "Not A Family"]).is_err());
    Ok(())
}
