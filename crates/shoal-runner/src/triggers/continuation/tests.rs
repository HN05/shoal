//! A continuing trigger's firings through the daemon's launch, review
//! requests and messages.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::test_support;
use shoal_protocol::triggers::RunOutcome;

use crate::stand_in::Fixture;
use crate::triggers::tests::{fire, outcomes, runs};

const PR: &str = "https://forge.example/team/repo/pulls/7";

fn review() -> String {
    format!(
        "[triggers.review]\non = 'webhook'\nagent = 'claude'\npr = '{PR}'\n\
         task = 'Review the new commits.'\ncontinue = true\n"
    )
}

/// Record `space` as a space this machine has, which a firing can
/// continue.
fn keep_present(fixture: &Fixture, space: &SpaceId) {
    let space = test_support::chat(space.as_str(), Some("repo"), "chat", "/repo".as_ref());
    fixture.recorded.spaces.lock().unwrap().push(space);
}

#[tokio::test]
async fn a_second_firing_for_a_subject_wakes_the_agent_the_first_started() {
    let fixture = Fixture::new(&review()).await;
    let started = fire(&fixture, "review").await.unwrap();
    let space = started.space_id.clone().unwrap();
    keep_present(&fixture, &space);

    let continued = fire(&fixture, "review").await.unwrap();

    assert_eq!(continued.outcome, RunOutcome::Continued);
    assert_eq!(continued.space_id.as_ref(), Some(&space));
    assert_eq!(
        fixture.recorded.opened_spaces(),
        std::slice::from_ref(&space)
    );
    let messages = fixture.recorded.messages.lock().unwrap().clone();
    let [(to, text)] = messages.as_slice() else {
        panic!("one message, not {messages:?}");
    };
    assert_eq!(to, &space);
    assert!(text.ends_with("Review the new commits."), "{text}");
}

#[tokio::test]
async fn a_firing_starts_another_space_once_its_subject_s_space_is_gone() {
    let fixture = Fixture::new(&review()).await;
    fire(&fixture, "review").await.unwrap();

    // Its agent still runs, but the space went: no overlap holds it back.
    fire(&fixture, "review").await.unwrap();

    let runs = runs(&fixture, "review").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Started, RunOutcome::Started]);
    assert_eq!(fixture.recorded.opened_spaces().len(), 2);
    assert!(fixture.recorded.messages.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_reviewer_s_second_firing_requests_its_review_and_sends_the_task() {
    let fixture = Fixture::new(&format!("{}mode = 'review'\n", review())).await;
    let started = fire(&fixture, "review").await.unwrap();
    let space = started.space_id.clone().unwrap();
    keep_present(&fixture, &space);

    let continued = fire(&fixture, "review").await.unwrap();

    assert_eq!(continued.outcome, RunOutcome::Continued);
    assert_eq!(continued.space_id.as_ref(), Some(&space));
    let requests = fixture.recorded.review_requests.lock().unwrap().clone();
    let reviewers: Vec<&SpaceId> = requests.iter().map(|(reviewer, _)| reviewer).collect();
    assert_eq!(reviewers, [&space]);
    let messages = fixture.recorded.messages.lock().unwrap().clone();
    let [(to, text)] = messages.as_slice() else {
        panic!("one message, not {messages:?}");
    };
    assert_eq!(to, &space);
    assert!(text.ends_with("Review the new commits."), "{text}");
}

#[tokio::test]
async fn a_review_request_that_starts_a_new_reviewer_moves_the_subject_there() {
    let fixture = Fixture::new(&format!("{}mode = 'review'\n", review())).await;
    let started = fire(&fixture, "review").await.unwrap();
    keep_present(&fixture, &started.space_id.unwrap());
    let new = SpaceId::from("new-reviewer");
    keep_present(&fixture, &new);
    *fixture.recorded.new_reviewer.lock().unwrap() = Some(new.clone());
    let replaced = fire(&fixture, "review").await.unwrap();

    // Only the new reviewer lives, so a firing that still went by the first
    // one would start another space.
    fixture.recorded.spaces.lock().unwrap().remove(0);
    let continued = fire(&fixture, "review").await.unwrap();

    assert_eq!(replaced.space_id.as_ref(), Some(&new));
    assert_eq!(
        (continued.outcome, continued.space_id.as_ref()),
        (RunOutcome::Continued, Some(&new))
    );
    let messages = fixture.recorded.messages.lock().unwrap().clone();
    let told: Vec<&SpaceId> = messages.iter().map(|(to, _)| to).collect();
    assert_eq!(told, [&new, &new]);
}
