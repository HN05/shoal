use quay_core::{
    Msg,
    views::{
        Action,
        thread::{Offered, QuestionCard},
    },
};
use shoal_protocol::item_numbers::ItemNumber;

use super::offer;

fn offered(label: &str, recommended: bool) -> Offered {
    Offered {
        recommended,
        pick: Action::new(label, Msg::OpenPalette),
    }
}

fn card(notes: &[&str], offered: Vec<Offered>) -> QuestionCard {
    QuestionCard {
        thread: ItemNumber {
            space: 2.into(),
            item: 1,
        },
        number: "2.1".to_owned(),
        title: "Onboarding state".to_owned(),
        prompt: String::new(),
        notes: notes.iter().map(ToString::to_string).collect(),
        offered,
        answer: String::new(),
        sending: Vec::new(),
        submit: None,
    }
}

/// The lines of `card` in twelve rows, which leave a long list without
/// notes eight picks between its two counts.
fn printed(card: &QuestionCard, choice: usize, columns: usize) -> Vec<String> {
    (offer(card, choice, columns, 12).lines.iter())
        .map(ToString::to_string)
        .collect()
}

#[test]
fn the_picks_show_numbered_under_the_notes_with_one_marked() {
    let card = card(
        &["Reason: No server to run"],
        vec![offered("SQLite", true), offered("Postgres", false)],
    );
    assert_eq!(
        printed(&card, 1, 60),
        [
            "  2.1 · Onboarding state",
            "  Reason: No server to run",
            "",
            "  1. SQLite · recommended",
            "› 2. Postgres",
        ]
    );
}

#[test]
fn a_mark_past_the_last_pick_stays_on_it_and_a_long_label_is_cut() {
    let card = card(&[], vec![offered("A file in the profile", true)]);
    assert_eq!(printed(&card, 7, 26)[2..], ["› 1. A file… · recommended"]);
}

#[test]
fn a_long_list_shows_the_picks_that_end_at_the_marked_one() {
    let many = (1..=20).map(|number| offered(&format!("Option {number}"), false));
    let card = card(&[], many.collect());
    let picks = |choice| printed(&card, choice, 40)[2..].to_vec();
    let from_first = picks(0);
    assert_eq!(from_first.len(), 9, "{from_first:?}");
    assert_eq!(from_first[0], "› 1. Option 1");
    assert_eq!(from_first[8], "  … 12 more");
    let past_the_first = picks(11);
    assert_eq!(past_the_first[0], "  … 4 before");
    assert_eq!(past_the_first[1], "  5. Option 5");
    assert_eq!(past_the_first[8], "› 12. Option 12");
    assert_eq!(past_the_first[9], "  … 8 more");
    let at_the_last = picks(19);
    assert_eq!(at_the_last.last().unwrap(), "› 20. Option 20");
}

#[test]
fn a_list_too_long_for_any_window_still_shows_the_marked_pick() {
    let many = (1..=20).map(|number| offered(&format!("Option {number}"), false));
    let card = card(&["Reason: a long one"], many.collect());
    let offer = offer(&card, 6, 40, 2);
    let shown: Vec<String> = offer.lines.iter().map(ToString::to_string).collect();
    assert_eq!(
        shown[3..],
        ["  … 6 before", "› 7. Option 7", "  … 13 more"],
        "{shown:?}"
    );
    assert_eq!(offer.marked, 4);
}
