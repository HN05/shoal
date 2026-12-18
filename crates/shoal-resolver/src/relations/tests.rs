use super::*;
use crate::stand_in::stand_in;

async fn counts(selector: &str) -> Vec<(Kind, usize, usize)> {
    let daemon = stand_in();
    let selector = selector.parse().unwrap();
    let counts = relation_counts(&daemon, Caller::root(), None, selector);
    let (counts, _) = counts.await.unwrap();
    (counts.into_iter())
        .map(|count| (count.step, count.total, count.noted))
        .collect()
}

#[tokio::test]
async fn a_space_counts_each_step_that_holds_entities_and_notes_blocked_children() {
    let counts = counts("s3").await;
    assert!(counts.contains(&(Kind::Space, 2, 1)), "{counts:?}");
    assert!(counts.contains(&(Kind::Thread, 2, 0)), "{counts:?}");
    let steps: Vec<Kind> = counts.iter().map(|count| count.0).collect();
    assert!(
        !steps.contains(&Kind::Approval),
        "an empty step is left out: {counts:?}"
    );
}

#[tokio::test]
async fn an_issue_counts_its_spaces_and_sub_issues_and_leaves_out_a_step_shoal_cannot_read() {
    let counts = counts("r12/i7").await;
    assert!(counts.contains(&(Kind::Space, 1, 0)), "{counts:?}");
    assert!(counts.contains(&(Kind::Issue, 2, 0)), "{counts:?}");
    let steps: Vec<Kind> = counts.iter().map(|count| count.0).collect();
    assert!(!steps.contains(&Kind::Pr), "{counts:?}");
}

#[tokio::test]
async fn counts_name_the_sources_that_listed_only_part_of_their_members() {
    let mut daemon = stand_in();
    daemon.unreachable = Some("the hub is offline".into());
    let counted = relation_counts(&daemon, Caller::root(), None, "s3".parse().unwrap());
    let (_, partial) = counted.await.unwrap();
    assert!(
        partial.iter().any(|note| note.contains("hub")),
        "{partial:?}"
    );
}

#[tokio::test]
async fn a_step_whose_listing_fails_says_why_instead_of_counting_none() {
    let mut daemon = stand_in();
    daemon.forge_down = true;
    let counted = relation_counts(&daemon, Caller::root(), None, "r12".parse().unwrap());
    let (counts, partial) = counted.await.unwrap();
    assert!(
        counts.iter().all(|count| count.step != Kind::Pr),
        "{counts:?}"
    );
    assert!(
        partial.iter().any(|note| note.contains("timed out")),
        "{partial:?}"
    );
}

#[tokio::test]
async fn an_entity_a_step_reaches_twice_counts_once() {
    let mut daemon = stand_in();
    let mut to_itself = daemon.alerts[0].clone();
    to_itself.recipient = serde_json::from_value(serde_json::json!({
        "number": 5, "id": "five", "name": "five",
    }))
    .ok();
    daemon.alerts = vec![to_itself];
    let counts = relation_counts(&daemon, Caller::root(), None, "a8".parse().unwrap());
    let (counts, _) = counts.await.unwrap();
    assert_eq!(
        counts.first().map(|count| count.total),
        Some(1),
        "{counts:?}"
    );
}
