use super::*;

/// Lookups as records keep them: of a PR's merge and of a push, in each
/// state.
pub(super) fn lookups() -> Vec<StoredLookup> {
    let pr = |number: u32| {
        Merged::Pr(
            format!("https://forge.example/team/repo/pulls/{number}")
                .parse()
                .unwrap(),
        )
    };
    let run = |number: u32| -> ItemRef {
        format!("https://forge.example/team/repo/actions/runs/{number}")
            .parse()
            .unwrap()
    };
    let stored = |merged, commit: &str, merged_at, runs, state| StoredLookup {
        state,
        ..StoredLookup::of(
            &SpaceId::from("work"),
            &MergeLookup {
                merged,
                commit: commit.into(),
                branch: "main".into(),
                merged_at: UnixTime::from_seconds(merged_at),
                looking: true,
                runs,
            },
        )
    };
    let push = Merged::Push("https://forge.example/team/repo.git".into());
    vec![
        stored(pr(12), "commit-0", 1, vec![run(3)], LookupState::Looking),
        stored(pr(12), "commit-1", 1, Vec::new(), LookupState::Looking),
        stored(push, "commit-2", 2, vec![run(4)], LookupState::Following),
        stored(pr(13), "commit-3", 3, Vec::new(), LookupState::Ended),
    ]
}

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
