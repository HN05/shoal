use super::*;
use crate::stand_in::{StandIn, stand_in};

async fn resolve_in(context: Option<&str>, text: &str) -> Result<Resolved> {
    let context = context.map(|id| SpaceId::from(id.to_owned()));
    let selector = text.parse().unwrap();
    resolve(&stand_in(), Caller::root(), context.as_ref(), selector).await
}

fn refusal(result: Result<Resolved>) -> String {
    format!("{:#}", result.unwrap_err())
}

#[tokio::test]
async fn a_space_resolves_to_its_id_where_the_caller_reads_it() {
    let resolved = resolve_in(None, "s3").await.unwrap();
    assert_eq!(resolved.selector.to_string(), "s3");
    assert!(
        matches!(&resolved.entity, Entity::Space { id, .. } if id.as_str() == "three"),
        "{resolved:?}"
    );
    let refused = refusal(resolve_in(None, "s4").await);
    assert!(refused.contains("s4 is not a space you read"), "{refused}");
    let refused = refusal(resolve_in(None, "s9").await);
    assert!(refused.contains("no space s9"), "{refused}");
}

#[tokio::test]
async fn an_item_without_its_repository_takes_the_context_s_and_reads_without_it() {
    let resolved = resolve_in(Some("three"), "pr42").await.unwrap();
    assert_eq!(resolved.selector.to_string(), "pr42");
    let Entity::Item { url } = &resolved.entity else {
        panic!("{resolved:?}");
    };
    assert_eq!(url.to_string(), "https://forge.example/team/shoal/pulls/42");
}

#[tokio::test]
async fn an_item_outside_the_context_keeps_its_repository() {
    let resolved = resolve_in(None, "r12/ci2765").await.unwrap();
    assert_eq!(resolved.selector.to_string(), "r12/ci2765");
    let refused = refusal(resolve_in(None, "i42").await);
    assert!(refused.contains("r1/i42"), "{refused}");
    let refused = refusal(resolve_in(None, "r13/i42").await);
    assert!(refused.contains("no repository r13"), "{refused}");
}

#[tokio::test]
async fn a_thread_resolves_in_the_context_s_space_and_refuses_the_other_kind() {
    let resolved = resolve_in(Some("three"), "t2").await.unwrap();
    assert_eq!(resolved.selector.to_string(), "t2");
    assert!(
        matches!(resolved.entity, Entity::Thread { number } if number.thread().to_string() == "s3/t2"),
        "{resolved:?}"
    );
    let refused = refusal(resolve_in(None, "s3/ap2").await);
    assert!(refused.contains("s3/t2 is a thread"), "{refused}");
    let refused = refusal(resolve_in(None, "s3/t7").await);
    assert!(refused.contains("no thread s3/t7"), "{refused}");
}

#[tokio::test]
async fn a_thread_s_post_resolves_where_the_thread_holds_it() {
    let resolved = resolve_in(Some("three"), "t2/post1").await.unwrap();
    assert_eq!(resolved.selector.to_string(), "t2/post1");
    assert!(
        matches!(resolved.entity, Entity::ThreadPost { thread, number: 1 } if thread.thread().to_string() == "s3/t2"),
        "{resolved:?}"
    );
    let refused = refusal(resolve_in(None, "s3/t2/post2").await);
    assert!(refused.contains("s3/t2/post2"), "{refused}");
}

#[tokio::test]
async fn an_issue_s_post_names_the_issue_and_its_number() {
    let resolved = resolve_in(Some("three"), "i7/post2").await.unwrap();
    assert_eq!(resolved.selector.to_string(), "i7/post2");
    let Entity::ItemPost { url, number: 2 } = &resolved.entity else {
        panic!("{resolved:?}");
    };
    assert_eq!(url.to_string(), "https://forge.example/team/shoal/issues/7");
}

#[tokio::test]
async fn a_review_resolves_by_its_number_in_its_workspace_or_on_its_pr() {
    let resolved = resolve_in(Some("three"), "review2").await.unwrap();
    assert_eq!(resolved.selector.to_string(), "review2");
    assert_eq!(
        resolved.entity,
        Entity::Review {
            workspace: SpaceId::from("three".to_owned()),
            number: 2
        }
    );
    let refused = refusal(resolve_in(None, "s3/review3").await);
    assert!(refused.contains("s3/review3"), "{refused}");
    let resolved = resolve_in(None, "r12/pr42/review1").await.unwrap();
    assert!(
        matches!(&resolved.entity, Entity::PrReview { number: 1, url } if url.to_string().ends_with("/pulls/42")),
        "{resolved:?}"
    );
}

#[tokio::test]
async fn a_review_another_machine_keeps_resolves_by_its_workspace_and_number() {
    let mut daemon = stand_in();
    daemon
        .reviews_elsewhere
        .push(SpaceId::from("three".to_owned()));
    let selector = "s3/review9".parse().unwrap();
    let resolved = resolve(&daemon, Caller::root(), None, selector)
        .await
        .unwrap();
    assert_eq!(
        resolved.entity,
        Entity::Review {
            workspace: SpaceId::from("three".to_owned()),
            number: 9
        }
    );
}

#[tokio::test]
async fn what_another_machine_may_hold_is_not_called_absent_while_the_hub_cannot_be_asked() {
    let offline = StandIn {
        unreachable: Some("connection refused".into()),
        ..stand_in()
    };
    for (text, unreachable) in [
        ("s99", Reason::MachineUnreachable),
        ("s99/t1", Reason::MachineUnreachable),
        ("r99", Reason::MachineUnreachable),
        ("r99/pr1", Reason::MachineUnreachable),
        ("s3/t99", Reason::NotFound),
    ] {
        for (daemon, expected) in [(&offline, unreachable), (&stand_in(), Reason::NotFound)] {
            let refused = resolve(daemon, Caller::root(), None, text.parse().unwrap()).await;
            let reason = Reason::of(&refused.unwrap_err());
            assert_eq!(reason, Some(expected), "{text}");
        }
    }
}
