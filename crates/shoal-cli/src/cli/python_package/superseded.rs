//! The pinned commands whose functions the package no longer generates,
//! since public methods of `shoal.rpc` do what each does.
/// Each superseded command's path, with the public methods that replace it.
pub(super) const SUPERSEDED: &[(&[&str], &[&str])] = &[
    (
        &["acquire", "containers"],
        &["shoal/leases/acquire_containers"],
    ),
    (
        &["acquire", "hold"],
        &["shoal/leases/acquire_hold", "shoal/threads/hold"],
    ),
    (&["acquire", "port"], &["shoal/leases/acquire_port"]),
    (&["acquire", "resource"], &["shoal/leases/acquire_resource"]),
    (&["acquire", "secret"], &["shoal/leases/acquire_secret"]),
    (&["acquire", "sim"], &["shoal/leases/acquire_simulator"]),
    (&["alert", "clear"], &["shoal/alerts/clear"]),
    (&["alert", "withdraw"], &["shoal/alerts/withdraw"]),
    (
        &["approvals"],
        &[
            "shoal/approvals/list",
            "shoal/approvals/show",
            "shoal/approvals/approve",
            "shoal/approvals/deny",
            "shoal/approvals/escalate",
            "shoal/approvals/withdraw",
        ],
    ),
    (&["approvals", "withdraw"], &["shoal/approvals/withdraw"]),
    (&["ci", "approve"], &["shoal/ci/approve"]),
    (
        &["ci", "cancel"],
        &["shoal/ci/act_on_run", "shoal/ci/act_on_checks"],
    ),
    (&["ci", "ls"], &["shoal/ci/list"]),
    (
        &["ci", "rerun"],
        &["shoal/ci/act_on_run", "shoal/ci/act_on_checks"],
    ),
    (&["ci", "run"], &["shoal/ci/start"]),
    (
        &["done"],
        &["shoal/assignments/done", "shoal/assignments/undo_done"],
    ),
    (&["edits"], &["shoal/edits/list"]),
    (&["edits", "claim"], &["shoal/edits/claim"]),
    (&["edits", "unclaim"], &["shoal/edits/unclaim"]),
    (&["files"], &["shoal/files/list"]),
    (
        &["files", "add"],
        &["shoal/files/add", "shoal/files/add_from"],
    ),
    (&["files", "cp"], &["shoal/files/copy"]),
    (&["files", "rm"], &["shoal/files/remove"]),
    (&["history", "sim"], &["shoal/leases/simulator_history"]),
    (&["issue", "close"], &["shoal/items/close"]),
    (
        &["issue", "edit"],
        &[
            "shoal/items/edit",
            "shoal/issues/edit_blockers",
            "shoal/issues/edit_sub_issues",
        ],
    ),
    (&["issue", "ls"], &["shoal/items/list"]),
    (&["issue", "open"], &["shoal/issues/open"]),
    (&["issue", "reopen"], &["shoal/items/reopen"]),
    (&["link"], &["shoal/items/link", "shoal/threads/link"]),
    (&["pr", "close"], &["shoal/items/close"]),
    (&["pr", "edit"], &["shoal/items/edit"]),
    (&["pr", "ls"], &["shoal/items/list"]),
    (&["pr", "reopen"], &["shoal/items/reopen"]),
    (&["pr", "review"], &["shoal/prs/review"]),
    (&["pr", "reviewers"], &["shoal/prs/reviewers"]),
    (&["pr", "update"], &["shoal/prs/update"]),
    (
        &["progress"],
        &[
            "shoal/progress/show",
            "shoal/progress/set_status",
            "shoal/progress/set_steps",
            "shoal/progress/add_blocker",
            "shoal/progress/remove_blocker",
        ],
    ),
    (
        &["ready"],
        &["shoal/assignments/ready", "shoal/assignments/unready"],
    ),
    (
        &["release", "containers"],
        &["shoal/leases/release_containers"],
    ),
    (
        &["release", "hold"],
        &["shoal/leases/release_hold", "shoal/threads/release"],
    ),
    (&["release", "port"], &["shoal/leases/release_port"]),
    (&["release", "resource"], &["shoal/leases/release_resource"]),
    (&["release", "secret"], &["shoal/leases/release_secret"]),
    (&["release", "sim"], &["shoal/leases/release_simulator"]),
    (&["review", "cancel"], &["shoal/reviews/cancel"]),
    (
        &["review", "ls"],
        &["shoal/reviews/list", "shoal/reviews/pending"],
    ),
    (&["review", "publish"], &["shoal/reviews/publish"]),
    (&["review", "submit"], &["shoal/reviews/submit"]),
    (&["review", "vouch"], &["shoal/reviews/vouch"]),
    (
        &["send"],
        &[
            "shoal/alerts/send",
            "shoal/threads/post",
            "shoal/threads/await_post",
        ],
    ),
    (&["sleep"], &["shoal/sleep/set"]),
    (&["thread", "add"], &["shoal/threads/add_edits"]),
    (&["thread", "forward"], &["shoal/threads/forward"]),
    (&["thread", "invite"], &["shoal/threads/invite"]),
    (&["thread", "list"], &["shoal/threads/list"]),
    (&["thread", "open"], &["shoal/threads/open"]),
    (&["thread", "remove"], &["shoal/threads/remove_edits"]),
    (
        &["thread", "switch"],
        &["shoal/threads/switch", "shoal/threads/current"],
    ),
    (&["unlink"], &["shoal/items/unlink", "shoal/threads/unlink"]),
];

pub(super) fn superseded(path: &[&str]) -> bool {
    SUPERSEDED.iter().any(|(superseded, _)| *superseded == path)
}
