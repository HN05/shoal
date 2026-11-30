use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::space_names::SpaceSelector;

use super::worker_selector;

fn into_workspace(disposable: bool) -> Launch {
    Launch {
        in_workspace: Some(SpaceChoice::Space(SpaceSelector::Number(4.into()))),
        disposable,
        ..Default::default()
    }
}

#[test]
fn the_workspaces_own_agent_is_no_disposable_space() {
    let selector = worker_selector(&into_workspace(false)).unwrap();
    assert_eq!(selector, SpaceSelector::Number(4.into()));

    let refused = format!("{:#}", worker_selector(&into_workspace(true)).unwrap_err());
    assert!(refused.contains("--disposable"), "{refused}");
}
