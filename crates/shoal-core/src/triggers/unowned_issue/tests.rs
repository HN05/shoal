use std::time::Duration;

use serde_json::json;
use shoal_ids::space_ids::SpaceId;

use super::{Matched, input};
use crate::{
    config::{Config, repo},
    paths::Paths,
    time::UnixTime,
    triggers::{Overlap, Source, Trigger},
};

fn trigger(text: &str) -> Trigger {
    let config = repo::parse(text).unwrap();
    config.triggers.into_values().next().unwrap()
}

fn matched() -> Matched {
    Matched {
        number: 12,
        url: "https://forge.example/team/repo/issues/12".into(),
        title: "main fails".into(),
        labels: vec!["main-broken".into()],
        blocked_spaces: vec![SpaceId::from("space-a")],
        unowned_since: UnixTime::from_seconds(1_800_000_000),
    }
}

#[test]
fn a_trigger_without_launch_keys_starts_urgently_on_the_issue_once_a_day() {
    let trigger = trigger(
        "[triggers.fix-main]\non = 'unowned_issue'\nlabel = 'main-broken'\npriority = 'urgent'",
    );
    let Source::UnownedIssue(source) = &trigger.source else {
        panic!("{:?}", trigger.source);
    };
    assert_eq!(source.label.as_deref(), Some("main-broken"));
    assert!(!source.blocking);
    assert_eq!(source.delay.duration(), Duration::from_secs(600));
    assert_eq!(trigger.overlap, Overlap::Parallel);
    assert_eq!(
        trigger.key_window.duration(),
        Duration::from_secs(24 * 3600)
    );

    let input = input("fix-main", &matched());
    assert_eq!(input.default_key.as_deref(), Some(matched().url.as_str()));
    let launch = trigger.launch.launch(&input, Some("repo".into())).unwrap();
    let issue = launch.issue.unwrap();
    assert_eq!(issue.named().unwrap().to_string(), matched().url);
    assert_eq!(launch.priority.unwrap().to_string(), "urgent");

    let written = toml::to_string(&trigger).unwrap();
    let read: Trigger = toml::from_str(&written).unwrap();
    assert_eq!(read, trigger);
}

#[test]
fn set_keys_replace_the_defaults() {
    let trigger = trigger(
        "[triggers.plan]\non = 'unowned_issue'\nblocking = true\ndelay = '1h'\n\
         overlap = 'skip'\nkey_window = '2h'\nmode = 'plan'\ntask = 'Look at {{ issue.title }}'",
    );
    let Source::UnownedIssue(source) = &trigger.source else {
        panic!("{:?}", trigger.source);
    };
    assert!(source.label.is_none() && source.blocking);
    assert_eq!(source.delay.duration(), Duration::from_secs(3600));
    assert_eq!(trigger.overlap, Overlap::Skip);
    assert_eq!(trigger.key_window.duration(), Duration::from_secs(2 * 3600));
    let launch = (trigger.launch)
        .launch(&input("plan", &matched()), None)
        .unwrap();
    assert_eq!(launch.task, ["Look at main fails"]);

    // A PR of its own takes the place of the matched issue.
    let own_pr = self::trigger(
        "[triggers.pr]\non = 'unowned_issue'\nlabel = 'x'\npr = 'https://github.com/o/r/pull/1'",
    );
    let launch = (own_pr.launch)
        .launch(&input("pr", &matched()), None)
        .unwrap();
    assert!(launch.issue.is_none() && launch.target.is_some());
}

#[test]
fn reading_refuses_a_trigger_that_matches_nothing_or_mixes_sources() {
    for text in [
        "[triggers.a]\non = 'unowned_issue'",
        "[triggers.a]\non = 'unowned_issue'\nblocking = false",
        "[triggers.a]\non = 'unowned_issue'\nlabel = ' '",
        "[triggers.a]\non = 'unowned_issue'\nlabel = 'x'\nevery = '1h'",
        "[triggers.a]\non = 'unowned_issue'\nlabel = 'x'\nsecret = 'hook'",
        "[triggers.a]\non = 'timer'\nevery = '1h'\nlabel = 'x'",
        "[triggers.a]\non = 'webhook'\ndelay = '1m'",
    ] {
        assert!(repo::parse(text).is_err(), "{text}");
    }
}

#[test]
fn a_global_trigger_needs_the_repository_whose_issues_it_matches() {
    let paths = Paths::for_test("/home/test");
    let trigger = "[triggers.fix]\non = 'unowned_issue'\nlabel = 'main-broken'\n";
    let refused = |text: &str| format!("{:#}", Config::parse(text, &paths).unwrap_err());
    let refusal = refused(trigger);
    assert!(refusal.contains("needs repository"), "{refusal}");
    let templated = format!("{trigger}repository = '{{{{ issue.url }}}}'\n");
    let refusal = refused(&templated);
    assert!(refusal.contains("needs repository"), "{refusal}");

    let config = Config::parse(&format!("{trigger}repository = 'shoal'\n"), &paths).unwrap();
    let launch = &config.triggers()["fix"].launch;
    assert_eq!(launch.static_repository().as_deref(), Some("shoal"));
}

#[test]
fn the_input_names_the_issue_and_the_spaces_it_blocks() {
    let input = input("fix-main", &matched());
    let document = &input.document;
    assert_eq!(document["trigger"], "fix-main");
    assert_eq!(
        document["issue"],
        json!({
            "number": 12,
            "url": "https://forge.example/team/repo/issues/12",
            "title": "main fails",
            "labels": ["main-broken"],
        })
    );
    assert_eq!(document["blocked_spaces"], json!(["space-a"]));
    let since = document["unowned_since"].as_str().unwrap();
    let parsed: jiff::Timestamp = since.parse().unwrap();
    assert_eq!(parsed.as_second(), 1_800_000_000);
}
