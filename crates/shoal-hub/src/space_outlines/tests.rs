use shoal_protocol::{
    subscriptions::{
        changes::Member,
        records::{Record, SpaceRecord},
    },
    test_support,
};

use super::*;
use crate::replica::tests::laptop;

pub(crate) fn outlines() -> Vec<StoredOutline> {
    let outline = |id: &str| SpaceOutline {
        id: SpaceId::from(id),
        number: SpaceNumber::new(4),
        name: SpaceName::from("Fix login".to_owned()),
        labels: Labels::new(),
        parent: SpaceId::root(),
        repository: None,
        worktree: None,
        unready: None,
    };
    let workspace = SpaceOutline {
        labels: Labels::from(["urgent".to_owned()]),
        parent: SpaceId::from("chat"),
        repository: Some(OutlinedRepository {
            name: "app".into(),
            origin: Some(OriginKey::stored("git.example/team/app")),
        }),
        worktree: Some(OutlinedWorktree {
            branch: Some(BranchName::from("fix-login")),
        }),
        ..outline("workspace")
    };
    let stored = |space| StoredOutline {
        machine: laptop(),
        space,
    };
    let bare = SpaceOutline {
        repository: Some(OutlinedRepository {
            name: "tool".into(),
            origin: None,
        }),
        worktree: Some(OutlinedWorktree { branch: None }),
        ..outline("bare")
    };
    let unready = (ListStatus::ALL.iter())
        .filter_map(|status| Unready::of(*status))
        .map(|unready| SpaceOutline {
            unready: Some(unready),
            ..outline(&format!("{unready:?}").to_lowercase())
        });
    ([workspace, outline("chat"), bare]
        .into_iter()
        .chain(unready))
    .map(stored)
    .collect()
}

/// The record of a workspace on `branch` in the repository `app`.
pub(crate) fn workspace(id: &str, branch: &str) -> Member {
    let workspace = test_support::workspace(id, "app", branch, "/work".as_ref());
    recorded(test_support::space(&workspace))
}

pub(crate) fn recorded(space: Space) -> Member {
    let spaces = vec![space.id.clone()];
    let record = Record::Space(Box::new(SpaceRecord { space, agent: None }));
    Member { record, spaces }
}

#[test]
fn an_outline_names_every_status_under_which_no_space_starts() {
    for status in ListStatus::ALL {
        let unready = Unready::of(*status);
        assert_eq!(unready.is_none(), status.takes_children(), "{status:?}");
        if let Some(unready) = unready {
            let named = serde_json::to_value(unready).unwrap();
            assert_eq!(named, serde_json::to_value(status).unwrap());
        }
    }
}
