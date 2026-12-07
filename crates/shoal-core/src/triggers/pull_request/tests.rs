use std::time::Duration;

use serde_json::json;

use super::{Pull, PullRequest, input};
use crate::{
    config::{Config, repo},
    paths::Paths,
    triggers::{Overlap, Source, Trigger},
};

const URL: &str = "https://forge.example/team/repo/pulls/7";

fn trigger(text: &str) -> Trigger {
    let config = repo::parse(text).unwrap();
    config.triggers.into_values().next().unwrap()
}

fn source(trigger: &Trigger) -> &PullRequest {
    match &trigger.source {
        Source::PullRequest(source) => source,
        other => panic!("{other:?}"),
    }
}

fn pull() -> Pull {
    Pull {
        number: 7,
        url: URL.into(),
        title: "Cache the listing".into(),
        labels: vec!["Review".into()],
        draft: false,
        head: "cache-listing".into(),
        head_sha: "abc123".into(),
        base: "main".into(),
        author: Some("alice".into()),
        requested_reviewers: vec!["Claude-Dev".into()],
    }
}

#[test]
fn a_consuming_trigger_starts_on_the_pr_once_per_label() {
    let trigger = trigger(
        "[triggers.review]\non = 'pull_request'\nlabel = 'review'\nconsume = true\nmode = 'review'",
    );
    let source = source(&trigger);
    assert!(source.consume);
    assert_eq!(trigger.overlap, Overlap::Parallel);
    assert_eq!(trigger.key_window.duration(), Duration::from_secs(600));

    let input = input("review", source, &pull());
    assert_eq!(input.default_key.as_deref(), Some(URL));
    assert_eq!(source.consumed_label(&pull()), Some("Review"));
    let launch = trigger.launch.launch(&input, Some("repo".into())).unwrap();
    assert!(launch.issue.is_none() && launch.target.is_some());
    assert_eq!(launch.mode.unwrap().as_str(), "review");

    let written = toml::to_string(&trigger).unwrap();
    let read: Trigger = toml::from_str(&written).unwrap();
    assert_eq!(read, trigger);
}

#[test]
fn a_trigger_that_keeps_its_label_keys_each_head_for_a_month() {
    let trigger = trigger(
        "[triggers.review]\non = 'pull_request'\nrequested_reviewer = 'claude-dev'\ndraft = false",
    );
    let source = source(&trigger);
    assert_eq!(
        trigger.key_window.duration(),
        Duration::from_secs(30 * 24 * 3600)
    );
    let input = input("review", source, &pull());
    assert_eq!(input.default_key, Some(format!("{URL}@abc123")));
    assert_eq!(source.consumed_label(&pull()), None);

    let written = toml::to_string(&trigger).unwrap();
    let read: Trigger = toml::from_str(&written).unwrap();
    assert_eq!(read, trigger);
}

#[test]
fn a_pr_meets_every_condition_the_trigger_sets() {
    let source = |label: Option<&str>, reviewer: Option<&str>, draft: Option<bool>| PullRequest {
        label: label.map(Into::into),
        requested_reviewer: reviewer.map(Into::into),
        draft,
        consume: false,
    };
    let pull = pull();
    assert!(source(None, None, None).matches(&pull));
    // Labels and logins match whatever their case.
    assert!(source(Some("review"), Some("claude-dev"), Some(false)).matches(&pull));
    assert!(!source(Some("other"), None, None).matches(&pull));
    assert!(!source(None, Some("bob"), None).matches(&pull));
    assert!(!source(None, None, Some(true)).matches(&pull));

    // A listing shows labels and drafts, not reviewers.
    let reviewer = source(Some("review"), Some("bob"), None);
    assert!(reviewer.matches_listed(&pull.labels, pull.draft));
    assert!(!reviewer.matches(&pull));
}

#[test]
fn reading_refuses_a_consume_without_a_label_or_another_sources_keys() {
    for text in [
        "[triggers.a]\non = 'pull_request'\nconsume = true",
        "[triggers.a]\non = 'pull_request'\nlabel = ' '",
        "[triggers.a]\non = 'pull_request'\nrequested_reviewer = ''",
        "[triggers.a]\non = 'pull_request'\nlabel = 'x'\ndelay = '1m'",
        "[triggers.a]\non = 'pull_request'\nblocking = true",
        "[triggers.a]\non = 'unowned_issue'\nlabel = 'x'\nconsume = true",
        "[triggers.a]\non = 'timer'\nevery = '1h'\ndraft = false",
    ] {
        assert!(repo::parse(text).is_err(), "{text}");
    }
}

#[test]
fn a_global_trigger_needs_the_repository_whose_prs_it_matches() {
    let paths = Paths::for_test("/home/test");
    let trigger = "[triggers.review]\non = 'pull_request'\nlabel = 'review'\n";
    let refusal = format!("{:#}", Config::parse(trigger, &paths).unwrap_err());
    assert!(refusal.contains("needs repository"), "{refusal}");
    let config = Config::parse(&format!("{trigger}repository = 'shoal'\n"), &paths).unwrap();
    assert!(config.triggers().contains_key("review"));
}

#[test]
fn the_input_names_the_pr() {
    let source = PullRequest {
        label: None,
        requested_reviewer: None,
        draft: None,
        consume: false,
    };
    let input = input("review", &source, &pull());
    assert_eq!(input.document["trigger"], "review");
    assert_eq!(
        input.document["pull_request"],
        json!({
            "number": 7,
            "url": URL,
            "title": "Cache the listing",
            "labels": ["Review"],
            "draft": false,
            "head": "cache-listing",
            "head_sha": "abc123",
            "base": "main",
            "author": "alice",
            "requested_reviewers": ["Claude-Dev"],
        })
    );
}
