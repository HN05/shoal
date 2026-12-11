use super::*;

/// Branch intents as their records keep them, one of each kind.
pub(super) fn intents() -> Vec<StoredIntent> {
    let intents = serde_json::json!([
        {"workspace_id": "work-0", "kind": "rename", "branch": "fix-9"},
        {"workspace_id": "work-1", "kind": "create", "branch": "fix-10"},
        {"workspace_id": "work-2", "kind": "pull_head", "branch": "fix-11"},
    ]);
    serde_json::from_value(intents).unwrap()
}

shoal_store::stored_record! {
    /// What core's workspace_renames table keeps of a branch intent beside
    /// its workspace and kind. No code reads it since the intents moved
    /// into records: core keeps the table, which the spaces' migration
    /// reads, until the floor passes that migration.
    IntentRecord(Record) in workspace_renames.record;
    samples = vec![Record { branch: BranchName::from("fix-9") }];
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Record {
    branch: BranchName,
}

/// The kinds of the journal's events of the space `id`.
fn journaled(db: &rusqlite::Connection, id: &SpaceId) -> Vec<String> {
    (shoal_store::test_support::journal::entries(db)
        .unwrap()
        .into_iter())
    .filter(|entry| entry.space.as_ref() == Some(id))
    .map(|entry| entry.kind)
    .collect()
}

#[test]
fn only_a_workspace_on_another_branch_journals_its_rename() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let id = shoal_store::test_support::seeds::ready_workspace(&tx, "repo", "work", "fix")
        .unwrap()
        .id;
    let before = journaled(&tx, &id);
    journal_renamed(&tx, &id, Some("fix".into())).unwrap();
    assert_eq!(journaled(&tx, &id), before);
    journal_renamed(&tx, &id, Some("old".into())).unwrap();
    let after = journaled(&tx, &id);
    assert_eq!(after[before.len()..], ["renamed"]);
}
