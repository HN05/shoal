use std::str::FromStr;

use shoal_protocol::launches::ItemChoice;
use shoal_protocol::test_support;

use super::*;

const PR: &str = "https://forge.example/team/repo/pulls/7";

fn pr_launch(url: &str) -> Launch {
    Launch {
        target: Some(StartTarget::from_str(url).unwrap()),
        ..Launch::default()
    }
}

fn subject(url: &str) -> Subject {
    Subject::of(&pr_launch(url)).unwrap()
}

fn started(entries: &[(&Subject, &str)]) -> Vec<(String, SpaceId)> {
    (entries.iter())
        .map(|(subject, space)| (subject.key.clone(), SpaceId::from(*space)))
        .collect()
}

fn live(spaces: &[&str]) -> HashSet<SpaceId> {
    spaces.iter().map(|space| SpaceId::from(*space)).collect()
}

#[test]
fn a_launch_s_pr_or_issue_is_its_subject() {
    assert_eq!(subject(PR).item, PR);
    // A URL that reaches the same PR another way is the same subject.
    assert_eq!(subject(&PR.replace("team", "Team")).key, subject(PR).key);
    let issue = |text: &str, repository: &str| {
        Subject::of(&Launch {
            repository: Some(repository.to_owned()),
            issue: Some(ItemChoice::Named(ItemInput::from_str(text).unwrap())),
            ..Launch::default()
        })
        .unwrap()
    };
    // A number is the repository's own.
    assert_eq!(issue("12", "repo").item, "#12");
    assert_ne!(issue("12", "repo").key, issue("12", "docs").key);
    assert_eq!(Subject::of(&Launch::default()), None);
}

#[test]
fn a_firing_continues_the_live_space_of_its_subject() {
    let (review, other) = (subject(PR), subject(&PR.replace("/7", "/8")));
    let started = started(&[(&review, "space-1"), (&other, "space-2")]);
    let continuation = decide(&review, &started, &live(&["space-1", "space-2"]));
    assert_eq!(continuation.space, Some(SpaceId::from("space-1")));
    assert!(continuation.ended.is_empty(), "{:?}", continuation.ended);
}

#[test]
fn a_firing_whose_subject_s_space_ended_starts_another_and_forgets_it() {
    let (review, other) = (subject(PR), subject(&PR.replace("/7", "/8")));
    let started = started(&[(&review, "space-1"), (&other, "space-2")]);
    let continuation = decide(&review, &started, &live(&["space-2"]));
    assert_eq!(continuation.space, None);
    assert_eq!(
        continuation.ended,
        [(review.key.clone(), SpaceId::from("space-1"))]
    );

    let continuation = decide(&review, &started, &live(&[]));
    assert_eq!(continuation.space, None);
    assert_eq!(continuation.ended, started);
}

#[test]
fn only_a_present_space_neither_done_nor_going_is_live() {
    let space = |id: &str| test_support::chat(id, Some("repo"), "chat", "/repo".as_ref());
    let done = Space {
        completion: Some(test_support::completion()),
        ..space("done")
    };
    let mut removing = space("removing");
    removing.space_state.presence = Presence::Removing;
    let mut failed = space("failed");
    failed.space_state.presence = Presence::Failed;
    let spaces = [space("ready"), done, removing, failed];
    assert_eq!(super::live(&spaces), live(&["ready"]));
}

#[test]
fn the_message_is_the_task_after_a_note_naming_the_subject() {
    let task = ["Review the new commits.".to_owned()];
    let text = message("review", &subject(PR), &task);
    assert!(text.contains(PR), "{text}");
    assert!(text.ends_with("Review the new commits."), "{text}");
    let text = message("review", &subject(PR), &[]);
    assert!(text.contains(PR), "{text}");
}
