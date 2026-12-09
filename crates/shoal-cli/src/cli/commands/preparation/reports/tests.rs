use std::path::Path;

use shoal_protocol::test_support::workspace;

use super::*;

#[test]
fn the_recorded_line_numbers_names_and_places_the_workspace() {
    let mut api = workspace("ws1", "repo", "api", Path::new("/work/api"));
    api.number = 84.into();
    assert_eq!(
        recorded_line(&api, "api", false),
        "Created workspace s84, api, on branch api at /work/api"
    );
    assert_eq!(
        recorded_line(&api, "api", true),
        "Opened workspace s84, api, on branch api at /work/api"
    );
}
