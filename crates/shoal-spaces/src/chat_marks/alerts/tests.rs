use shoal_protocol::protocol::AlertTarget;

use super::*;

#[test]
fn a_message_down_keeps_the_indentation_of_its_first_line() {
    let set = AlertTarget::Spaces { spaces: Vec::new() };
    let text = alert_text(&set, Some("\n \n    shoal view [[pr42]]\nThen reply.\n\n"));
    assert_eq!(text, "    shoal view [[pr42]]\nThen reply.");
    assert!(
        shoal_selectors::references(&text).unwrap().is_empty(),
        "{text}"
    );
}
