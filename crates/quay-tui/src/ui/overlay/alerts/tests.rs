use quay_core::{
    Msg,
    views::{Action, alerts::AlertView},
};
use ratatui::style::Color;
use shoal_protocol::alerts::AlertKind;

use super::alert_lines;
use crate::ui::Palette;

fn alert(space: Option<&str>, machine: Option<&str>, text: &str) -> AlertView {
    AlertView {
        kind: AlertKind::PushFailed,
        space: space.map(str::to_owned),
        machine: machine.map(str::to_owned),
        text: text.to_owned(),
        time: "5m".to_owned(),
        open: None,
        read: Action::new("Mark read", Msg::ReadAlerts(Vec::new())),
    }
}

fn printed(alert: &AlertView, on_cursor: bool, columns: usize) -> Vec<String> {
    (alert_lines(alert, on_cursor, Palette::default(), columns).iter())
        .map(|line| line.to_string().trim_end().to_owned())
        .collect()
}

#[test]
fn an_alert_shows_whom_it_is_about_over_what_it_tells() {
    let about = alert(Some("fix"), Some("mini"), "push failed; approve it again");
    assert_eq!(
        printed(&about, false, 40),
        [
            "",
            "  fix · mini                        5m",
            "  push failed; approve it again",
        ]
    );
    let unnamed = printed(&alert(None, None, "Stopped work"), true, 40);
    assert_eq!(unnamed[1], "▌ Shoal                             5m");
}

#[test]
fn an_alert_s_text_is_cut_after_its_first_lines() {
    let long = alert(Some("fix"), None, &"word ".repeat(40));
    let lines = printed(&long, false, 30);
    assert_eq!(lines.len(), 5, "{lines:?}");
    assert!(lines[4].ends_with('…'), "{lines:?}");
    assert!(
        lines.iter().all(|line| line.chars().count() <= 30),
        "{lines:?}"
    );
}

#[test]
fn the_alert_on_the_cursor_is_filled_across_the_columns() {
    let palette = Palette {
        highlight: Some(Color::Indexed(8)),
        ..Palette::default()
    };
    let lines = alert_lines(&alert(Some("fix"), None, "push failed"), true, palette, 30);
    for line in &lines[1..] {
        assert_eq!(line.width(), 30, "{line}");
        assert_eq!(line.style.bg, Some(Color::Indexed(8)), "{line}");
    }
    assert_eq!(lines[0].width(), 0);
}
