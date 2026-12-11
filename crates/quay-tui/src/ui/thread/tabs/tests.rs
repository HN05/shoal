use quay_core::views::thread::ThreadTab;
use ratatui::style::Modifier;
use shoal_protocol::item_numbers::ItemNumber;

use super::{fitting, label, mark};
use crate::ui::Palette;

fn tab(waits: bool, resolved: bool) -> ThreadTab {
    ThreadTab {
        thread: ItemNumber::default(),
        number: "1.1".to_owned(),
        title: "Which layout?".to_owned(),
        waits,
        resolved,
    }
}

fn marked(waits: bool, resolved: bool) -> String {
    mark(&tab(waits, resolved))
        .iter()
        .map(|span| span.content.as_ref())
        .collect()
}

#[test]
fn a_tab_marks_a_thread_that_waits_before_one_that_is_resolved() {
    assert_eq!(marked(true, true), "? ");
    assert_eq!(marked(false, true), "✔ ");
    assert_eq!(marked(false, false), "");
}

#[test]
fn only_the_tab_that_shows_is_reversed() {
    let reversed = |shown| {
        (label(Vec::new(), "session", Palette::default(), shown).iter())
            .all(|span| span.style.add_modifier.contains(Modifier::REVERSED))
    };
    assert!(reversed(true));
    assert!(!reversed(false));
}

#[test]
fn every_tab_shows_where_they_all_fit() {
    assert_eq!(fitting(&[9, 10, 10], 2, 33), 0..3);
}

#[test]
fn tabs_that_do_not_fit_give_way_around_the_one_that_shows() {
    let widths = [10; 6];
    assert_eq!(fitting(&widths, 0, 42), 0..3);
    assert_eq!(fitting(&widths, 3, 42), 3..6);
    assert_eq!(fitting(&widths, 5, 42), 3..6);
}

#[test]
fn the_tab_that_shows_stays_even_when_it_alone_is_too_wide() {
    assert_eq!(fitting(&[30, 30], 1, 20), 1..2);
}
