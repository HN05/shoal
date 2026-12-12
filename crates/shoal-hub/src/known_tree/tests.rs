use serde_json::json;

use super::*;

#[test]
fn a_kept_tree_reads_back_with_its_machines_and_parents() {
    let directory: Directory = serde_json::from_value(json!({
        "machines": [{
            "id": "laptop", "number": 1, "kind": "machine", "name": "laptop", "version": "1",
            "joined_at": 1, "last_seen": 2, "connected": true, "hub": false,
        }],
        "spaces": [{
            "machine": "laptop",
            "id": "child",
            "number": 4,
            "name": "child",
            "parent": "coordinator",
            "status": "working",
            "reported_at": 3,
            "worktree": {},
        }, {
            "machine": "laptop",
            "id": "going",
            "number": 5,
            "name": "going",
            "status": "removing",
            "parent": SpaceId::ROOT,
            "reported_at": 3,
            "worktree": {},
        }],
    }))
    .unwrap();
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = crate::test_support::write(&mut db).unwrap();
    let here = MemberId::from("desk".to_owned());
    store(&tx, Known::of(&here, &directory)).unwrap();
    let (machine, kept) = load(&tx.state()).unwrap().clone().directory();
    assert_eq!(machine, here);
    assert_eq!(kept.machines[0].name, "laptop");
    assert_eq!(kept.machines[0].number, 1);
    let child = &kept.spaces[0];
    assert_eq!(child.machine, MemberId::from("laptop".to_owned()));
    assert_eq!(child.space.parent, SpaceId::from("coordinator".to_owned()));
    assert_eq!(kept.spaces[1].space.parent, SpaceId::root());
}

/// Trees as machines keep them, which take every part of their shape, a
/// space unready in each status.
pub(super) fn trees() -> Vec<Known> {
    let unready = (ListStatus::ALL.iter()).enumerate().map(|(index, status)| {
        json!({
            "id": format!("space-{index}"),
            "number": index + 10,
            "name": "going",
            "repository": null,
            "parent": SpaceId::ROOT,
            "machine": "laptop",
            "unready": status,
        })
    });
    let ready = json!({
        "id": "child",
        "number": 4,
        "name": "child",
        "repository": {"origin": "git@forge.example:team/repo.git",
            "url": "https://forge.example/team/repo.git", "name": "repo"},
        "parent": "coordinator",
        "machine": "laptop",
        "unready": null,
        "worktree": {"branch": "child"},
    });
    let bare_repository = json!({
        "id": "other",
        "number": 5,
        "name": "other",
        "repository": {"name": "local"},
        "parent": SpaceId::ROOT,
        "machine": "desk",
        "unready": null,
        "worktree": {},
    });
    let spaces: Vec<_> = [ready, bare_repository]
        .into_iter()
        .chain(unready)
        .collect();
    let tree = json!({
        "machine": "desk",
        "machines": [
            {"id": "laptop", "number": 0, "name": "laptop"},
            {"id": "desk", "number": 0, "name": "desk"},
        ],
        "spaces": spaces,
    });
    vec![serde_json::from_value(tree).unwrap()]
}
