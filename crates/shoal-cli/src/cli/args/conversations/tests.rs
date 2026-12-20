use super::*;

fn pr(number: u64) -> NamedItem {
    named(
        LinkKind::Pr,
        RepositoryItem {
            repository: None,
            number,
        },
    )
}

#[test]
fn conversations_and_their_posts_parse() {
    assert_eq!(
        conversation_arg("t2"),
        Ok(ConversationArg::Thread(ThreadNumber::Own(2)))
    );
    assert_eq!(
        conversation_arg("t2/post3"),
        Ok(ConversationArg::ThreadPost {
            thread: ThreadNumber::Own(2),
            post: 3
        })
    );
    assert_eq!(conversation_arg("pr42"), Ok(ConversationArg::Item(pr(42))));
    assert_eq!(
        conversation_arg("pr42/post5"),
        Ok(ConversationArg::ItemPost {
            item: pr(42),
            post: 5
        })
    );
}

#[test]
fn an_issue_or_pr_url_is_a_conversation() {
    let url = "https://forge.example/team/project/issues/5";
    let Ok(ConversationArg::Item(item)) = conversation_arg(url) else {
        panic!("{url} is not an issue");
    };
    assert_eq!(
        (item.kind, item.input.to_string(), item.repository),
        (LinkKind::Issue, url.to_owned(), None)
    );
}

#[test]
fn other_kinds_are_not_conversations() {
    let refused = conversation_arg("s3").unwrap_err();
    assert!(refused.contains("s3"), "{refused}");
    assert!(conversation_arg("ci2765").is_err());
    let run = "https://forge.example/team/project/actions/runs/7";
    let refused = conversation_arg(run).unwrap_err();
    assert!(refused.contains("not a conversation"), "{refused}");
}
