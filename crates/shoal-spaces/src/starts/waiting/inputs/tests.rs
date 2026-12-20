use std::collections::{BTreeSet, HashSet};

use shoal_ids::space_ids::SpaceId;
use shoal_store::Key;
use shoal_store::kinds::Kind;
use shoal_store::space_records::SpaceKind;
use shoal_store::watches::Changes;

use super::changed_workspaces;

#[test]
fn only_space_keys_name_workspaces_and_a_rebuild_names_every_one() {
    let keys = HashSet::from([
        (SpaceKind::NAME, Key::from("ui")),
        ("pending_plans", Key::from("worktree")),
    ]);

    let named = changed_workspaces(&Changes::Keys(keys));

    assert_eq!(named, Some(BTreeSet::from([SpaceId::from("ui")])));
    assert_eq!(changed_workspaces(&Changes::Rebuild), None);
}
