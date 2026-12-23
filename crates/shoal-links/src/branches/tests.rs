use shoal_forge_types::branches::ForgeBranch;
use shoal_refs::{BranchName, CommitId};

use super::without_queue_branches;

fn branch(name: &str) -> ForgeBranch {
    ForgeBranch {
        name: BranchName::from(name),
        head: CommitId::from("0123456789abcdef0123456789abcdef01234567"),
        committed_at: None,
        protected: false,
    }
}

#[test]
fn a_listing_leaves_out_the_merge_queues_branches() {
    let branches = [
        "main",
        "shoal/queue/main",
        "shoal/queue/release",
        "shoal/queued",
        "fix",
    ];

    let listed = without_queue_branches(branches.into_iter().map(branch).collect());

    let names: Vec<&str> = listed.iter().map(|branch| branch.name.as_str()).collect();
    assert_eq!(names, ["main", "shoal/queued", "fix"]);
}
