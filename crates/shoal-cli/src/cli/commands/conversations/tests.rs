use super::*;
use crate::cli::args::conversations::conversation_arg;

fn no_data() -> OutcomeData {
    OutcomeData {
        of: None,
        reason: None,
        issue: None,
    }
}

fn resolved(
    conversation: &str,
    space: Option<&str>,
    outcome: Option<OutcomeKind>,
    data: OutcomeData,
    undo: bool,
) -> Result<Resolution> {
    let space = space.map(SpaceArg::parse).transpose()?;
    let conversation = conversation_arg(conversation).map_err(anyhow::Error::msg)?;
    resolution(conversation, space, outcome, data, undo)
}

fn refusal(resolution: Result<Resolution>) -> String {
    match resolution {
        Ok(resolution) => panic!("resolve was not refused: {resolution:?}"),
        Err(refused) => refused.to_string(),
    }
}

#[test]
fn a_thread_settles_with_an_outcome_and_a_review_thread_without_one() -> Result<()> {
    let thread = resolved("t2", None, Some(OutcomeKind::Fixed), no_data(), false)?;
    let Resolution::Thread(ThreadNumber::Own(2), resolving) = thread else {
        panic!("t2 did not settle its thread: {thread:?}");
    };
    assert_eq!(resolving.outcome, Some(OutcomeKind::Fixed));
    for (undo, expected) in [(false, true), (true, false)] {
        let review = resolved("pr8/post3", Some("s4"), None, no_data(), undo)?;
        let Resolution::ReviewThread {
            post: 3,
            resolved,
            space: Some(_),
            ..
        } = review
        else {
            panic!("pr8/post3 did not resolve its review thread: {review:?}");
        };
        assert_eq!(resolved, expected);
    }
    Ok(())
}

#[test]
fn resolve_refuses_conversations_without_a_thread_it_settles() {
    let cases = [
        ("pr8", "close it with shoal pr close"),
        ("i4", "close it with shoal issue close"),
        ("i4/post2", "is an issue's comment"),
        ("t2/post1", "a thread resolves as a whole"),
    ];
    for (conversation, expected) in cases {
        let outcome = Some(OutcomeKind::Fixed);
        let refused = refusal(resolved(conversation, None, outcome, no_data(), false));
        assert!(refused.contains(expected), "{conversation}: {refused}");
    }
}

#[test]
fn resolve_refuses_arguments_of_the_other_kind_of_thread() {
    let outcome = refusal(resolved(
        "pr8/post3",
        None,
        Some(OutcomeKind::Fixed),
        no_data(),
        false,
    ));
    let reason = OutcomeData {
        reason: Some("not a bug".into()),
        ..no_data()
    };
    let reason = refusal(resolved("pr8/post3", None, None, reason, false));
    for refused in [outcome, reason] {
        assert!(refused.contains("resolves without one"), "{refused}");
    }
    let space = Some(OutcomeKind::Fixed);
    let space = refusal(resolved("t2", Some("s4"), space, no_data(), false));
    assert!(space.contains("names its space"), "{space}");
    let bare = refusal(resolved("t2", None, None, no_data(), false));
    assert!(bare.contains("specify an outcome"), "{bare}");
}
