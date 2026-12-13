use quay_core::views::thread::{ApprovalCard, QuestionCard, Request};
use shoal_protocol::item_numbers::ItemNumber;

use super::{Card, card};
use crate::ui::thread::tabs::Tab;

fn thread(item: u32) -> ItemNumber {
    ItemNumber {
        item,
        ..ItemNumber::default()
    }
}

fn question(item: u32) -> Request {
    Request::Question(QuestionCard {
        thread: thread(item),
        number: format!("3.{item}"),
        title: "Mock the clock?".to_owned(),
        prompt: "Which one?".to_owned(),
        notes: Vec::new(),
        offered: Vec::new(),
        answer: String::new(),
        sending: Vec::new(),
        submit: None,
    })
}

fn approval() -> Request {
    Request::Approval(ApprovalCard {
        number: "3.2".to_owned(),
        space: "Fix the cache".to_owned(),
        title: "push".to_owned(),
        reason: String::new(),
        body: None,
        warnings: Vec::new(),
        deciding: None,
        running: false,
        actions: Vec::new(),
    })
}

#[test]
fn the_session_decides_approvals_and_points_to_questions() {
    assert!(matches!(
        card(Tab::Session, &approval()),
        Some(Card::Approval(_))
    ));
    assert!(matches!(
        card(Tab::Session, &question(1)),
        Some(Card::Elsewhere(_))
    ));
}

#[test]
fn a_thread_answers_only_its_own_question() {
    let tab = Tab::Thread(thread(1));

    assert!(matches!(card(tab, &question(1)), Some(Card::Question(_))));
    assert!(card(tab, &question(2)).is_none());
    assert!(card(tab, &approval()).is_none());
}
