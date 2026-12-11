use quay_core::views::alerts::AlertView;
use shoal_protocol::alerts::AlertKind;

use super::alerts;

fn alert(space: Option<&str>, text: &str) -> AlertView {
    AlertView {
        kind: AlertKind::PushFailed,
        space: space.map(str::to_owned),
        machine: None,
        text: text.to_owned(),
        time: "5m".to_owned(),
    }
}

fn printed(alerts_shown: &[AlertView], columns: usize) -> Option<String> {
    alerts(alerts_shown, columns).map(|line| line.to_string())
}

#[test]
fn no_unread_alert_takes_no_line() {
    assert_eq!(printed(&[], 80), None);
}

#[test]
fn the_newest_alert_shows_with_its_space_and_how_many_more_wait() {
    let unread = [
        alert(Some("fix"), "push failed\napprove it again"),
        alert(None, "older"),
        alert(None, "oldest"),
    ];
    assert_eq!(
        printed(&unread, 80).as_deref(),
        Some(" ! fix: push failed · 5m · 2 more")
    );
    assert_eq!(printed(&unread[1..2], 80).as_deref(), Some(" ! older · 5m"));
}

#[test]
fn a_long_alert_is_cut_before_its_time() {
    let unread = [alert(None, "a message that is far too long to fit")];
    assert_eq!(
        printed(&unread, 24).as_deref(),
        Some(" ! a message that … · 5m")
    );
}
