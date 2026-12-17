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
fn other_kinds_are_not_conversations() {
    let refused = conversation_arg("s3").unwrap_err();
    assert!(refused.contains("s3"), "{refused}");
    assert!(conversation_arg("ci2765").is_err());
}
