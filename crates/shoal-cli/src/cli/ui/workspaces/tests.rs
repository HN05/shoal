use std::path::Path;

use super::*;
use shoal_protocol::test_support;

#[test]
fn a_picker_leaves_a_hidden_space_out() {
    let shown = test_support::workspace("shown", "repo", "shown", Path::new("/shown"));
    let mut hidden = test_support::workspace("hidden", "repo", "hidden", Path::new("/hidden"));
    hidden.hidden = true;
    let offers = Offers::default();
    let entries = offered_entries(
        vec![shown.into(), hidden.into()],
        &offers,
        Palette::stdout(true),
    );
    let ids: Vec<_> = entries.into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, ["shown"]);
}
