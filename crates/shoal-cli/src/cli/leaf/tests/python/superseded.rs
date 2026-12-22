//! The pinned commands whose functions the package no longer generates,
//! since public methods of `shoal.rpc` do what each does.
use std::collections::BTreeSet;

use anyhow::{Result, ensure};
use serde_json::Value;

/// Each superseded command's path, with the public methods that replace it.
pub(super) const SUPERSEDED: &[(&[&str], &[&str])] = &[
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
];

pub(super) fn superseded(path: &[&str]) -> bool {
    SUPERSEDED.iter().any(|(superseded, _)| *superseded == path)
}

#[test]
fn each_superseded_command_is_pinned_and_its_methods_are_public() -> Result<()> {
    let pinned: BTreeSet<&[&str]> = (super::super::outputs().into_iter())
        .map(|output| output.path)
        .collect();
    let document: Value = serde_json::from_str(&shoal_rpc::openrpc::text())?;
    let methods: BTreeSet<&str> = (document["methods"].as_array().into_iter().flatten())
        .filter_map(|method| method["name"].as_str())
        .collect();
    for (path, replacements) in SUPERSEDED {
        ensure!(
            pinned.contains(path),
            "`shoal {}` is no pinned command",
            path.join(" ")
        );
        for method in *replacements {
            ensure!(methods.contains(method), "{method} is no public method");
        }
    }
    Ok(())
}
