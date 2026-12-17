use crate::activity::posts::Post;
use crate::activity::view::{Comment, Details, Review, ReviewComment, SubmittedReviewState};
use crate::items::item::ItemState;
use crate::numbers::CommentId;

fn comment(id: u64, created_at: &str) -> Comment {
    Comment {
        id: CommentId::new(id),
        post: None,
        author: "octo".into(),
        created_at: created_at.into(),
        body: format!("comment {id}"),
        reactions: Vec::new(),
    }
}

fn review_comment(id: u64, created_at: &str) -> ReviewComment {
    ReviewComment {
        id: CommentId::new(id),
        post: None,
        thread: CommentId::new(id),
        author: "octo".into(),
        created_at: created_at.into(),
        path: "src/lib.rs".into(),
        line: Some(3),
        body: format!("inline {id}"),
        resolved: Some(false),
        resolver: None,
        reactions: Vec::new(),
    }
}

fn details(comments: Vec<Comment>, inline: Vec<ReviewComment>) -> Details {
    let review = Review {
        author: "octo".into(),
        state: SubmittedReviewState::Commented,
        submitted_at: "2026-01-01T10:00:00Z".into(),
        commit: None,
        body: String::new(),
        comments: inline,
    };
    Details {
        number: 42,
        title: "Fix the login".into(),
        state: ItemState::Open,
        author: "octo".into(),
        created_at: "2026-01-01T09:00:00Z".into(),
        labels: Vec::new(),
        assignees: Vec::new(),
        milestone: None,
        body: "The body".into(),
        pr: None,
        comments: Some(comments),
        reviews: Some(vec![review]),
        reactions: Vec::new(),
        dependencies: None,
    }
}

/// The comment ID of each post from 2 on.
fn numbered(details: &Details) -> Vec<u64> {
    (2..)
        .map_while(|number| details.post(number))
        .map(|post| match post {
            Post::Comment(comment) => comment.id.get(),
            Post::ReviewComment(comment) => comment.id.get(),
            Post::Body => unreachable!("the body is post 1"),
        })
        .collect()
}

#[test]
fn comments_and_review_comments_number_by_when_they_were_made() {
    let mut details = details(
        vec![
            comment(10, "2026-01-01T10:00:00Z"),
            comment(11, "2026-01-01T12:00:00+01:00"),
        ],
        vec![review_comment(20, "2026-01-01T10:30:00Z")],
    );
    details.number_posts();
    assert_eq!(details.post(1), Some(Post::Body));
    assert_eq!(numbered(&details), [10, 20, 11]);
}

#[test]
fn a_review_comment_counts_from_its_reviews_submission() {
    // The review in `details` was submitted at 10:00, after this draft.
    let mut details = details(
        vec![comment(10, "2026-01-01T09:45:00Z")],
        vec![review_comment(20, "2026-01-01T09:30:00Z")],
    );
    details.number_posts();
    assert_eq!(numbered(&details), [10, 20]);
}

#[test]
fn comments_made_together_keep_the_order_the_forge_listed() {
    let made = "2026-01-01T10:00:00Z";
    let mut details = details(
        vec![comment(11, made), comment(10, made)],
        vec![review_comment(5, made)],
    );
    details.number_posts();
    assert_eq!(numbered(&details), [11, 10, 5]);
}

#[test]
fn a_post_past_the_last_comment_is_none() {
    let mut details = details(vec![comment(10, "2026-01-01T10:00:00Z")], Vec::new());
    details.number_posts();
    assert_eq!(details.post(3), None);
}
