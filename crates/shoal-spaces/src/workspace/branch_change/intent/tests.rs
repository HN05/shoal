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
