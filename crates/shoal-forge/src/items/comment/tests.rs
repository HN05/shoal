use super::*;
use crate::activity::view::ViewRequests;
use shoal_forge_types::activity::view::{Comment, Review, ReviewComment, SubmittedReviewState};
use shoal_forge_types::items::attach::Attachment;
use shoal_forge_types::items::item::ItemState;
use shoal_forge_types::numbers::CommentId;

#[test]
fn comment_subjects_list_discussion_then_inline_comments() {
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
    let listed: Vec<_> = comment_subjects(&details).collect();
    assert_eq!(
        listed,
        [
            Subject::Comment(CommentId::new(10)),
            Subject::ReviewComment(CommentId::new(20)),
            Subject::ReviewComment(CommentId::new(21)),
        ]
    );
}

#[test]
fn an_edit_needs_a_body_or_an_attachment() {
    let edit = |body: Option<&str>, attached: &[&str]| CommentEdit {
        post: 3,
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

/// A Forgejo PR 8 whose comment 5 is post 2 and whose review 3 holds the
/// review comment 7, post 3, answering `review_comments` for review 3.
fn forgejo_discussion(review_comments: crate::test_support::Reply) -> crate::test_support::Server {
    use crate::test_support::{json_reply, routed};
    use serde_json::json;

    routed(vec![
        ("GET", "/reviews/3/comments", review_comments),
        (
            "GET",
            "/pulls/8/reviews",
            json_reply(
                json!([{"id": 3, "comments_count": 1, "state": "COMMENT", "body": "",
                "user": {"login": "bot"}, "submitted_at": "2026-12-03T10:00:00Z"}]),
            ),
        ),
        (
            "GET",
            "/issues/8/comments",
            json_reply(
                json!([{"id": 5, "body": "Looks right.", "user": {"login": "ann"},
                "created_at": "2026-12-02T10:00:00Z"}]),
            ),
        ),
        ("GET", "/issues/8/timeline", json_reply(json!([]))),
        (
            "GET",
            "/pulls/8",
            json_reply(
                json!({"number": 8, "title": "Fix", "state": "open", "body": "Body",
                "user": {"login": "me"}, "created_at": "2026-12-01T10:00:00Z",
                "head": {"ref": "topic", "sha": "head"}, "base": {"ref": "main"}}),
            ),
        ),
    ])
}

fn review_comment_seven() -> crate::test_support::Reply {
    crate::test_support::json_reply(serde_json::json!([{"id": 7, "path": "a.rs",
        "position": 4, "original_position": 0, "body": "Nit", "user": {"login": "bot"},
        "created_at": "2026-12-03T09:00:00Z", "resolver": null}]))
}

fn only_reads(server: &crate::test_support::Server) -> bool {
    (server.received().iter()).all(|request| request.line.starts_with("GET "))
}

#[tokio::test]
async fn a_partial_discussion_numbers_no_posts_and_refuses_post_lookups() -> Result<()> {
    use crate::test_support::{agent_on, repo_on};
    use shoal_forge_types::backends::ForgeKind;
    use shoal_forge_types::items::{link::LinkKind, reference::ItemInput, reference::ItemRef};

    let server = forgejo_discussion((403, Vec::new(), br#"{"message": "Forbidden"}"#.to_vec()));
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "token");
    let pull = ItemRef::in_repository(&repo, LinkKind::Pr, &ItemInput::Number(8))?;
    let view = repo.view(&account, ItemKind::Pr, &pull, true).await;
    assert!(
        (view.errors.iter()).any(|error| error.contains("reviews/3/comments")),
        "{:?}",
        view.errors
    );
    let comments = view.details.unwrap().comments.unwrap();
    assert_eq!(comments[0].post, None, "{comments:?}");
    let Err(refused) = repo.find_post(&account, ItemKind::Pr, 8, 2).await else {
        panic!("a post lookup over a partial discussion succeeded");
    };
    assert!(
        refused.to_string().contains("could not read every comment"),
        "{refused:#}"
    );
    assert!(only_reads(&server), "{:?}", server.received());
    Ok(())
}

#[tokio::test]
async fn a_complete_discussion_numbers_posts_but_refuses_comment_only_actions() -> Result<()> {
    use crate::items::review::thread::ThreadRequests;
    use crate::test_support::{agent_on, repo_on};
    use shoal_forge_types::backends::ForgeKind;
    use shoal_forge_types::items::{link::LinkKind, reference::ItemInput, reference::ItemRef};
    use shoal_forge_types::numbers::PullNumber;

    let server = forgejo_discussion(review_comment_seven());
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "token");
    let pull = ItemRef::in_repository(&repo, LinkKind::Pr, &ItemInput::Number(8))?;
    let view = repo.view(&account, ItemKind::Pr, &pull, true).await;
    let details = view.details.unwrap();
    assert_eq!(details.comments.unwrap()[0].post, Some(2));
    assert_eq!(details.reviews.unwrap()[0].comments[0].post, Some(3));
    let Err(refused) = repo.post_thread(&account, PullNumber::new(8), 2).await else {
        panic!("a plain comment's thread was found");
    };
    assert!(
        refused.to_string().contains("not a review comment"),
        "{refused:#}"
    );
    let edit = |post| CommentEdit {
        post,
        body: Some("Changed".into()),
        attachments: Vec::new(),
    };
    for (post, refusal) in [(1, "is the body of pr8"), (4, "pr8/post4 does not exist")] {
        let edit = edit(post);
        let edited = repo.edit_own_comment(&account, ItemKind::Pr, 8, &edit, false);
        let Err(refused) = edited.await else {
            panic!("an edit of post {post} succeeded");
        };
        assert!(refused.to_string().contains(refusal), "{refused:#}");
    }
    assert!(only_reads(&server), "{:?}", server.received());
    Ok(())
}
