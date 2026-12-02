use super::*;

fn lookup(commit: &str, merged_at: i64) -> MergeLookup {
    MergeLookup {
        merged: Merged::Push("origin".into()),
        commit: commit.into(),
        branch: "main".into(),
        merged_at: UnixTime::from_seconds(merged_at),
        looking: true,
        runs: Vec::new(),
    }
}

#[test]
fn lookups_go_in_the_order_of_their_merges_then_by_commit() {
    let mut lookups = vec![lookup("ccc", 2), lookup("bbb", 1), lookup("aaa", 1)];
    in_merge_order(&mut lookups);
    let commits: Vec<_> = lookups
        .iter()
        .map(|lookup| lookup.commit.as_str())
        .collect();
    assert_eq!(commits, ["aaa", "bbb", "ccc"]);
}
