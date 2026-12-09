use super::*;
use crate::forge::{
    activity::view::{Comment, Details},
    items::{item::ItemState, link::ItemKind},
    numbers::CommentId,
};

fn issue(body: &str, comments: usize) -> ItemView {
    let comment = |id: usize| Comment {
        id: CommentId::new(id as u64),
        author: "ada".into(),
        created_at: "2026-12-01T10:00:00Z".into(),
        body: format!("Comment {id}: {}", "word ".repeat(40)),
        reactions: Vec::new(),
    };
    ItemView {
        url: "https://forge.example/team/app/issues/34".parse().unwrap(),
        kind: ItemKind::Issue,
        details: Some(Details {
            number: 34,
            title: "Crash".into(),
            state: ItemState::Open,
            author: "ada".into(),
            created_at: "2026-12-01T09:00:00Z".into(),
            labels: Vec::new(),
            assignees: Vec::new(),
            milestone: None,
            body: body.into(),
            pr: None,
            comments: Some((1..=comments).map(comment).collect()),
            reviews: None,
            reactions: Vec::new(),
            dependencies: None,
        }),
        check_logs: Vec::new(),
        errors: Vec::new(),
    }
}

#[test]
fn an_item_that_fits_stays_whole() {
    let view = issue("Body.", 3);
    let (text, left_out) = fitted(&view, ITEM_BYTES);
    assert_eq!(left_out, LeftOut::Nothing);
    assert_eq!(text, super::text(&view));
}

#[test]
fn a_long_item_leaves_out_the_fewest_oldest_comments_that_make_it_fit() {
    let view = issue("Body.", 10);
    let limit = super::text(&view).len() - 300;
    let (text, left_out) = fitted(&view, limit);
    let LeftOut::OldestComments(dropped) = left_out else {
        panic!("{left_out:?}: {text}");
    };
    assert!(text.len() <= limit, "{text}");
    assert!(
        super::text(&without_oldest_comments(&view, dropped - 1)).len() > limit,
        "dropped {dropped}: {text}"
    );
    assert!(!text.contains("Comment 1:"), "{text}");
    assert!(text.contains("Comment 10:"), "{text}");
}

#[test]
fn an_item_too_long_without_comments_stops_at_a_line_that_fits() {
    let body = "日本語 line\n".repeat(2000);
    let view = issue(&body, 2);
    let (text, left_out) = fitted(&view, 4096);
    assert_eq!(left_out, LeftOut::Rest);
    assert!(
        text.len() <= 4096 && text.ends_with("日本語 line\n"),
        "{text}"
    );
    assert!(text.starts_with("Issue #34: Crash\n"), "{text}");
}

#[test]
fn a_cut_inside_a_long_line_ends_on_a_character() {
    let text = format!("{}é", "a".repeat(9));
    assert_eq!(cut(&text, 10), "a".repeat(9));
}
