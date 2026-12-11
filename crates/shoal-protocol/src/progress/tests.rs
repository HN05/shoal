use serde_json::json;

use super::*;

#[test]
fn step_names_become_single_lines_within_the_limit() {
    assert_eq!(
        step_name(" Fix\tthe\ntimeout "),
        Some("Fix the timeout".into())
    );
    assert_eq!(step_name("\n \t"), None);
    let long = step_name(&"x".repeat(600)).unwrap();
    assert!(long.len() <= crate::validate::MAX_MESSAGE_LEN && long.ends_with('…'));
    assert!(validate_line("step names", &long).is_ok());
}

#[test]
fn a_blocker_keeps_its_json_and_refuses_a_url_of_another_kind() {
    let pull = "https://forge.example/team/repo/pulls/8";
    let blocker: Blocker = serde_json::from_value(json!({"pr": pull})).unwrap();
    assert_eq!(serde_json::to_value(&blocker).unwrap(), json!({"pr": pull}));
    let issue: Blocker = serde_json::from_value(json!({"issue": "42"})).unwrap();
    assert_eq!(issue, Blocker::Issue(ItemInput::Number(42)));
    for mismatched in [
        json!({"pr": "https://forge.example/team/repo/issues/8"}),
        json!({"ci_run": pull}),
        json!({"issue": pull}),
    ] {
        assert!(serde_json::from_value::<Blocker>(mismatched).is_err());
    }
}

#[test]
fn a_blocker_is_an_issue_by_number_an_item_by_url_or_else_a_space() {
    let parsed = |input: &str| input.parse::<Blocker>().unwrap();
    assert_eq!(parsed("i12"), Blocker::Issue("12".parse().unwrap()));
    assert_eq!(parsed("s4"), Blocker::Space("s4".into()));
    assert!("12".parse::<Blocker>().is_err());
    assert!(matches!(
        NamedBlocker::parse("pr8").unwrap(),
        NamedBlocker::Resolve(_)
    ));
    let issue = "https://github.com/team/app/issues/7";
    assert_eq!(parsed(issue), Blocker::Issue(issue.parse().unwrap()));
    let pr = "https://github.com/team/app/pull/8";
    assert_eq!(parsed(pr), Blocker::Pr(pr.parse().unwrap()));
    let run = "https://github.com/team/app/actions/runs/9";
    assert_eq!(parsed(run), Blocker::CiRun(run.parse().unwrap()));
    assert_eq!(parsed("api"), Blocker::Space("api".into()));
    assert!(
        "https://github.com/team/app/tree/topic"
            .parse::<Blocker>()
            .is_err()
    );
}

#[test]
fn an_item_is_the_blocker_of_its_kind() {
    for url in [
        "https://github.com/team/app/issues/7",
        "https://github.com/team/app/pull/8",
        "https://github.com/team/app/actions/runs/9",
    ] {
        let item: ItemRef = url.parse().unwrap();
        assert_eq!(
            Blocker::from(item),
            url.parse::<Blocker>().unwrap(),
            "{url}"
        );
    }
}

#[test]
fn a_step_number_counts_from_one_and_refuses_zero() {
    let number: StepNumber = serde_json::from_value(json!(2)).unwrap();
    assert_eq!(
        (number.position(), serde_json::to_value(number).unwrap()),
        (1, json!(2))
    );
    assert!(serde_json::from_value::<StepNumber>(json!(0)).is_err());
    assert_eq!("2".parse::<StepNumber>().unwrap(), number);
    assert!("0".parse::<StepNumber>().is_err());
}

#[test]
fn a_step_number_keeps_its_position() {
    for position in [0, 1, usize::MAX - 1] {
        assert_eq!(StepNumber::at(position).position(), position);
    }
    let steps = ["Reproduce", "Fix"];
    let numbered: Vec<_> = StepNumber::numbered(&steps)
        .map(|(number, step)| (number.to_string(), number.of(&steps) == Some(step)))
        .collect();
    assert_eq!(numbered, [("1".into(), true), ("2".into(), true)]);
}

#[test]
fn a_number_alone_takes_the_repository_of_the_space_it_blocks() {
    let numbered = |input: &str| NamedBlocker::parse(input).unwrap().numbered();
    assert_eq!(numbered("i4"), Some((LinkKind::Issue, 4)));
    assert_eq!(numbered("pr5"), Some((LinkKind::Pr, 5)));
    assert_eq!(numbered("ci6"), Some((LinkKind::Ci, 6)));
    for named in ["r2/pr5", "s3", "https://github.com/team/app/pull/8"] {
        assert_eq!(numbered(named), None, "{named}");
    }
}

#[test]
fn a_blocker_reads_back_as_it_writes() {
    let blockers = [
        Blocker::Space("s12".into()),
        Blocker::Space("d3b4682d-1a69-4f74-aa0b-c0e570a25302".into()),
        Blocker::Issue(ItemInput::Number(42)),
        "https://github.com/team/app/issues/7".parse().unwrap(),
        "https://github.com/team/app/pull/8".parse().unwrap(),
        "https://github.com/team/app/actions/runs/9"
            .parse()
            .unwrap(),
    ];
    for blocker in blockers {
        let read: Blocker = blocker.to_string().parse().unwrap();
        assert_eq!(read, blocker, "{blocker}");
    }
}
