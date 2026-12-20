use serde_json::{Value, json};

use super::*;

fn summary(id: &str, parent: &str, extra: Value) -> SpaceSummary {
    let mut value = json!({
        "id": id, "number": 1, "parent": parent, "name": id, "status": "waiting",
    });
    if let (Value::Object(fields), Value::Object(extra)) = (&mut value, extra) {
        fields.extend(extra);
    }
    serde_json::from_value(value).unwrap()
}

fn derived(summaries: impl IntoIterator<Item = SpaceSummary>) -> Vec<Derived> {
    (summaries.into_iter())
        .map(|summary| Derived {
            summary,
            repository: None,
        })
        .collect()
}

fn ids(ids: &[&str]) -> BTreeSet<SpaceId> {
    ids.iter().map(|id| SpaceId::from(*id)).collect()
}

fn changed(applied: &Applied) -> BTreeSet<SpaceId> {
    (applied.changed.iter())
        .map(|summary| summary.id.clone())
        .collect()
}

/// `parent` above `child` above `grandchild`, beside `other`.
fn tree() -> Sent {
    let mut sent = Sent::default();
    let root = SpaceId::root();
    sent.replace(derived([
        summary("parent", root.as_str(), json!({})),
        summary("child", "parent", json!({})),
        summary("grandchild", "child", json!({})),
        summary("other", root.as_str(), json!({})),
    ]))
    .unwrap();
    sent
}

#[test]
fn a_derivation_reports_only_what_changed_of_the_spaces_it_covers() {
    let mut sent = Sent::default();
    let root = SpaceId::root();
    let root = root.as_str();
    sent.replace(derived([
        summary("same", root, json!({})),
        summary("changed", root, json!({})),
        summary("gone", root, json!({})),
    ]))
    .unwrap();
    let among = ids(&["same", "changed", "gone", "new"]);
    let applied = sent
        .apply(
            &among,
            derived([
                summary("same", root, json!({})),
                summary("changed", root, json!({"works": true})),
                summary("new", root, json!({})),
            ]),
        )
        .unwrap();
    assert_eq!(changed(&applied), ids(&["changed", "new"]));
    assert_eq!(applied.removed, [SpaceId::from("gone")]);
    let held: BTreeSet<SpaceId> = sent.ids().iter().cloned().collect();
    assert_eq!(held, ids(&["same", "changed", "new"]));
}

#[test]
fn a_change_the_spaces_below_read_derives_the_whole_subtree_again() {
    let mut sent = tree();
    let root = SpaceId::root();
    let working = summary("parent", root.as_str(), json!({"status": "working"}));
    let applied = sent.apply(&ids(&["parent"]), derived([working])).unwrap();
    assert_eq!(applied.relatives, ids(&["child", "grandchild"]));

    let working = json!({"status": "working", "works": true});
    let works = summary("parent", root.as_str(), working);
    let applied = sent.apply(&ids(&["parent"]), derived([works])).unwrap();
    assert_eq!(changed(&applied), ids(&["parent"]));
    assert!(applied.relatives.is_empty(), "{:?}", applied.relatives);
}

#[test]
fn a_removed_space_derives_the_spaces_below_it_again() {
    let mut sent = tree();
    let applied = sent.apply(&ids(&["child"]), Vec::new()).unwrap();
    assert_eq!(applied.removed, [SpaceId::from("child")]);
    assert_eq!(applied.relatives, ids(&["grandchild"]));
}

#[test]
fn a_renamed_space_derives_the_summaries_that_name_it_again() {
    let mut sent = tree();
    let root = SpaceId::root();
    let thread = json!({
        "id": 1, "space_number": 1, "item": 1, "space_id": "child", "space": "child",
        "kind": "question", "name": "Which database?", "opener": "user",
        "holder": {"kind": "space", "id": "child"}, "created_at": 0, "posts": [],
    });
    let naming = summary("other", root.as_str(), json!({"threads": [thread]}));
    sent.apply(&ids(&["other"]), derived([naming])).unwrap();

    let mut renamed = summary("child", "parent", json!({}));
    renamed.name = "renamed".into();
    let applied = sent.apply(&ids(&["child"]), derived([renamed])).unwrap();
    assert!(
        applied.relatives.contains(&SpaceId::from("other")),
        "{:?}",
        applied.relatives
    );
}

#[test]
fn a_workspace_derives_again_when_a_workspace_it_builds_on_changes_its_branch() {
    let mut sent = Sent::default();
    let root = SpaceId::root();
    let unfinished = |branch: &str, stack: &[&str]| json!({"unfinished": {"branch": branch, "stack": stack, "started_at": 0}});
    sent.replace(derived([
        summary("base", root.as_str(), unfinished("base", &[])),
        summary("stacked", root.as_str(), unfinished("stacked", &["base"])),
    ]))
    .unwrap();
    let rebased = summary("base", root.as_str(), unfinished("base-2", &[]));
    let applied = sent.apply(&ids(&["base"]), derived([rebased])).unwrap();
    assert_eq!(applied.relatives, ids(&["stacked"]));
}

#[test]
fn the_held_ids_stay_shared_until_a_space_comes_or_goes() {
    let mut sent = tree();
    let before = sent.ids();
    let root = SpaceId::root();
    let working = summary("other", root.as_str(), json!({"status": "working"}));
    sent.apply(&ids(&["other"]), derived([working])).unwrap();
    assert!(Arc::ptr_eq(&before, &sent.ids()));
    sent.apply(&ids(&["other"]), Vec::new()).unwrap();
    let other = SpaceId::from("other");
    let after = sent.ids();
    assert!(!after.contains(&other), "{after:?}");
    assert!(before.contains(&other), "{before:?}");
}
