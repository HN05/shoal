use quay_core::{
    Msg,
    fixtures::{model_with, snapshot, space, workspace},
    views::{Action, Kept, NoticeView, alerts::AlertView},
};
use shoal_protocol::alerts::AlertKind;

use super::{alerts, notice};

fn alert(space: Option<&str>, text: &str) -> AlertView {
    AlertView {
        kind: AlertKind::PushFailed,
        space: space.map(str::to_owned),
        machine: None,
        text: text.to_owned(),
        time: "5m".to_owned(),
        open: None,
        read: Action::new("Mark read", Msg::ReadAlerts(Vec::new())),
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
        Some(" ! fix: push failed · 5m · 2 more  ctrl+n read")
    );
    assert_eq!(
        printed(&unread[1..2], 80).as_deref(),
        Some(" ! older · 5m  ctrl+n read")
    );
}

#[test]
fn a_long_alert_is_cut_before_its_time() {
    let unread = [alert(None, "a message that is far too long to fit")];
    assert_eq!(
        printed(&unread, 24).as_deref(),
        Some(" ! a message that … · 5m")
    );
}

/// The notice of a model whose space went while the user wrote `text` to
/// it.
fn kept(text: &str) -> NoticeView {
    let mut model = model_with(vec![space(workspace("w1", 1, "fix", 0))]);
    model.update(Msg::SelectSpace("w1".into()));
    model.update(Msg::EditComposer(text.to_owned()));
    model.update(snapshot(Vec::new()));
    model.screen().notices.remove(0)
}

fn shown(notice_shown: &NoticeView, copied: bool) -> Vec<String> {
    let lines = notice(notice_shown, 80, copied);
    lines.iter().map(ToString::to_string).collect()
}

#[test]
fn a_notice_shows_what_the_user_wrote_under_the_key_that_copies_it() {
    let lines = shown(&kept("first\nsecond"), false);
    let (told, unsent) = lines.split_at(lines.len() - 2);
    assert!(told.concat().contains("ctrl+y copy"), "{told:?}");
    assert_eq!(unsent, ["   first", "   second"]);
}

#[test]
fn a_notice_shows_the_first_lines_of_a_long_text_and_how_many_more_it_has() {
    let lines = shown(&kept("1\n2\n3\n4\n5\n6"), false);
    assert_eq!(
        lines[lines.len() - 5..],
        ["   1", "   2", "   3", "   4", "   … 2 more lines"]
    );
}

#[test]
fn a_notice_that_keeps_commands_names_them_at_the_key_that_copies_them() {
    let commands = NoticeView {
        kept: Some(Kept::Commands(
            "shoal run --workspace s1 -- true".to_owned(),
        )),
        ..kept("first")
    };
    let told = shown(&commands, false).concat();
    assert!(told.contains("ctrl+y copy the commands"), "{told}");
}

#[test]
fn a_notice_tells_that_its_text_was_copied() {
    let told = shown(&kept("first"), true).concat();
    assert!(
        told.contains("copied") && !told.contains("ctrl+y"),
        "{told}"
    );
}

#[test]
fn a_notice_longer_than_the_columns_wraps_and_keeps_its_keys() {
    let long = NoticeView {
        detail: "no agent selected ".repeat(8),
        kept: None,
        ..kept("first")
    };
    let lines = shown(&long, false);
    assert!(lines.len() > 1, "{lines:?}");
    assert!(
        lines.iter().all(|line| line.chars().count() <= 80),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|line| line.contains("ctrl+x dismiss")),
        "{lines:?}"
    );
}
