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
    (
        &["done"],
        &["shoal/assignments/done", "shoal/assignments/undo_done"],
    ),
    (&["edits"], &["shoal/edits/list"]),
    (&["edits", "claim"], &["shoal/edits/claim"]),
    (&["edits", "unclaim"], &["shoal/edits/unclaim"]),
    (&["link"], &["shoal/items/link", "shoal/threads/link"]),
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
    (&["history", "sim"], &["shoal/leases/simulator_history"]),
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
];

pub(super) fn superseded(path: &[&str]) -> bool {
    SUPERSEDED.iter().any(|(superseded, _)| *superseded == path)
}
