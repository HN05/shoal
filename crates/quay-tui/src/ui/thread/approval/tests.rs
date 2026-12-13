use quay_core::{
    Model, Msg,
    fixtures::{approval, issue_proposal, model_with, space, workspace},
    views::{
        Main,
        thread::{ApprovalCard, Request},
    },
};
use shoal_protocol::subscriptions::records::Record;

use super::{DESCRIPTION_ROWS, lines};

/// The card of `request`, which the space `w1` makes.
fn card(request: shoal_protocol::approvals::ApprovalRequest) -> ApprovalCard {
    let mut model: Model = model_with(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Approval(Box::new(request)),
    ]);
    model.update(Msg::SelectSpace("w1".into()));
    let Main::Thread(view) = model.screen().main else {
        panic!("expected a thread");
    };
    match view.requests.into_iter().next() {
        Some(Request::Approval(card)) => card,
        request => panic!("expected an approval: {request:?}"),
    }
}

fn text(card: &ApprovalCard, choice: usize) -> Vec<String> {
    (lines(card, choice, crate::ui::Palette::default(), 60).iter())
        .map(|line| line.to_string())
        .collect()
}

#[test]
fn the_option_the_cursor_is_on_is_marked_and_one_past_the_last_marks_the_last() {
    let card = card(approval("w1", 1, 2));
    let marked = |choice| {
        let shown = text(&card, choice);
        let options: Vec<_> = (shown.iter())
            .filter(|line| line.contains("(y)") || line.contains("(n)"))
            .cloned()
            .collect();
        let at = options.iter().position(|line| line.starts_with('›'));
        (options.len(), at)
    };
    assert_eq!(marked(0), (2, Some(0)));
    assert_eq!(marked(1), (2, Some(1)));
    assert_eq!(marked(9), (2, Some(1)));
}

#[test]
fn a_long_description_is_cut_and_tells_how_much_it_hides() {
    let mut card = card(issue_proposal("w1", 1, 3));
    card.body = Some(vec!["A line."; DESCRIPTION_ROWS + 5].join("\n\n"));
    let shown = text(&card, 0);
    let hidden: Vec<_> = (shown.iter()).filter(|line| line.contains("… +")).collect();
    assert_eq!(hidden.len(), 1, "{shown:#?}");
    assert!(
        shown.iter().any(|line| line.contains("Approve")),
        "{shown:#?}"
    );
}

#[test]
fn a_decision_the_daemon_has_yet_to_confirm_shows_in_place_of_the_options() {
    let mut card = card(approval("w1", 1, 2));
    card.deciding = Some(false);
    let shown = text(&card, 0);
    assert!(
        shown.iter().any(|line| line.contains("Denying"))
            && !shown.iter().any(|line| line.contains("(y)")),
        "{shown:#?}"
    );
}
