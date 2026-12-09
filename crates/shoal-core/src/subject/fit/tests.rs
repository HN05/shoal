use proptest::{collection::vec, prelude::*};

use super::*;
use crate::{
    forge::{
        activity::view::{Comment, Details},
        ci::checks::CheckLog,
        items::{item::ItemState, link::ItemKind},
        numbers::CommentId,
    },
    test_support::properties::config,
};

fn issue(body: &str, comments: Vec<String>) -> ItemView {
    let comments = (comments.into_iter().enumerate())
        .map(|(index, body)| Comment {
            id: CommentId::new(index as u64 + 1),
            author: "ada".into(),
            created_at: "2026-12-01T10:00:00Z".into(),
            body,
            reactions: Vec::new(),
        })
        .collect();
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
            comments: Some(comments),
            reviews: None,
            reactions: Vec::new(),
            dependencies: None,
        }),
        check_logs: Vec::new(),
        errors: Vec::new(),
    }
}

/// `count` comments, each naming its number.
fn numbered(count: usize) -> Vec<String> {
    (1..=count)
        .map(|id| format!("Comment {id}: {}", "word ".repeat(40)))
        .collect()
}

#[test]
fn an_item_that_fits_stays_whole() {
    let view = issue("Body.", numbered(3));
    let (text, left_out) = fitted(&view, ITEM_BYTES);
    assert_eq!(left_out, LeftOut::Nothing);
    assert_eq!(text, super::text(&view));
}

#[test]
fn a_long_item_leaves_out_the_fewest_oldest_comments_that_make_it_fit() {
    let view = issue("Body.", numbered(10));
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
fn an_item_too_long_without_comments_leaves_them_out_and_stops_at_a_line() {
    let body = "日本語 line\n".repeat(2000);
    let view = issue(&body, numbered(2));
    let (text, left_out) = fitted(&view, 4096);
    assert_eq!(left_out, LeftOut::Rest { comments: 2 });
    assert!(
        text.len() <= 4096 && text.ends_with("日本語 line\n"),
        "{text}"
    );
    assert!(text.starts_with("Issue #34: Crash\n"), "{text}");
}

#[test]
fn a_cut_keeps_a_check_log_ahead_of_the_comments() {
    let mut view = issue("Body.", numbered(40));
    view.check_logs = vec![CheckLog {
        url: view.url.to_string(),
        name: "test".into(),
        job_url: None,
        text: "assertion failed".into(),
        truncated: false,
        failed_step: None,
    }];
    let shortest = super::text(&without_oldest_comments(&view, 40));
    let (text, left_out) = fitted(&view, shortest.len() - 1);
    assert_eq!(left_out, LeftOut::Rest { comments: 40 });
    assert!(!text.contains("Comment "), "{text}");
    assert!(text.contains(&format!("{}: test\n", view.url)), "{text}");
}

#[test]
fn a_cut_inside_a_long_line_ends_on_a_character() {
    let text = format!("{}é", "a".repeat(9));
    assert_eq!(cut(&text, 10), "a".repeat(9));
}

proptest! {
    #![proptest_config(config())]

    /// The text never passes its limit, and leaves out comments only when
    /// the whole item does not fit, and no more of them than it must.
    #[test]
    fn fitted_text_keeps_to_its_limit_and_leaves_out_no_more_than_it_must(
        body in "[a-zé日 \n]{0,600}",
        comments in vec("[a-zé日 \n]{0,200}", 0..12),
        limit in 0usize..3000,
    ) {
        let view = issue(&body, comments.clone());
        let (text, left_out) = fitted(&view, limit);
        prop_assert!(text.len() <= limit, "{} bytes over {limit}", text.len());
        let fits = |dropped| super::text(&without_oldest_comments(&view, dropped)).len() <= limit;
        match left_out {
            LeftOut::Nothing => prop_assert!(fits(0)),
            LeftOut::OldestComments(dropped) => {
                prop_assert!(dropped > 0 && fits(dropped) && !fits(dropped - 1));
            }
            LeftOut::Rest { comments: dropped } => {
                prop_assert_eq!(dropped, comments.len());
                prop_assert!(!fits(dropped));
            }
        }
    }
}
