use super::*;
use shoal_forge_types::activity::view::{Comment, Review, ReviewComment, SubmittedReviewState};
use shoal_forge_types::items::attach::Attachment;
use shoal_forge_types::items::item::ItemState;

#[test]
fn comments_list_discussion_then_inline_comments_with_their_authors_and_bodies() {
    let comment = |id, author: &str| Comment {
        id,
        post: None,
        author: author.into(),
        created_at: String::new(),
        body: format!("comment {id}"),
        reactions: Vec::new(),
    };
    let review_comment = |id, author: &str| ReviewComment {
        id,
        post: None,
        thread: id,
        author: author.into(),
        created_at: String::new(),
        path: String::new(),
        line: None,
        body: format!("comment {id}"),
        resolved: None,
        resolver: None,
        reactions: Vec::new(),
    };
    let details = Details {
        number: 4,
        title: String::new(),
        state: ItemState::Open,
        author: "ann".into(),
        created_at: String::new(),
        labels: Vec::new(),
        assignees: Vec::new(),
        milestone: None,
        dependencies: None,
        body: String::new(),
        pr: None,
        comments: Some(vec![comment(CommentId::new(10), "bob")]),
        reviews: Some(vec![Review {
            author: "bot".into(),
            state: SubmittedReviewState::Commented,
            submitted_at: String::new(),
            commit: None,
            body: String::new(),
            comments: vec![
                review_comment(CommentId::new(20), "bot"),
                review_comment(CommentId::new(21), "me"),
            ],
        }]),
        reactions: Vec::new(),
    };
    let listed: Vec<_> = comments(&details)
        .map(|shown| (shown.subject, shown.author, shown.body))
        .collect();
    assert_eq!(
        listed,
        [
            (Subject::Comment(CommentId::new(10)), "bob", "comment 10"),
            (
                Subject::ReviewComment(CommentId::new(20)),
                "bot",
                "comment 20"
            ),
            (
                Subject::ReviewComment(CommentId::new(21)),
                "me",
                "comment 21"
            ),
        ]
    );
}

#[test]
fn an_edit_needs_a_body_or_an_attachment() {
    let edit = |body: Option<&str>, attached: &[&str]| CommentEdit {
        comment: CommentId::new(3),
        body: body.map(str::to_owned),
        attachments: (attached.iter())
            .map(|path| Attachment {
                path: path.into(),
                alt: None,
            })
            .collect(),
    };
    assert!(edit(Some("Fixed"), &[]).validate().is_ok());
    assert!(edit(Some(" \n"), &[]).validate().is_err());
    assert!(edit(Some(" \n"), &["shot.png"]).validate().is_ok());
    assert!(edit(None, &["shot.png"]).validate().is_ok());
    assert!(edit(None, &[]).validate().is_err());
}
