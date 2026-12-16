use shoal_daemon_base::log::elapsed;
use shoal_protocol::model::{ContinuedFrom, TakenOver};

use crate::time::UnixTime;

/// What became of the machine a space was taken over from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Left<'a> {
    /// The machine named so handed the space over with a final package.
    HandedOver(&'a str),
    /// The machine named so went away, so work after its package stays
    /// there.
    Away(&'a str),
}

/// What the agent of a space taken over from its package reads of it, at
/// `now`: when the machine it `left` built the package, which work stayed
/// there, the copy it continues from as `taken_over` says, and for a
/// `worktree` the Git operation the package cut off.
pub(crate) fn taken_over_note(
    taken_over: &TakenOver,
    left: Left<'_>,
    worktree: bool,
    now: UnixTime,
) -> String {
    let age = elapsed(now.duration_since(taken_over.packaged_at));
    let mut sentences = vec![match left {
        Left::HandedOver(machine) => {
            format!("Machine {machine} built the package this space continues from {age} ago.")
        }
        Left::Away(machine) => {
            let stays = format!(
                "Machine {machine} built the package this space continues from {age} ago; its work after that stays on {machine}"
            );
            match worktree {
                true => format!(
                    "{stays}, which sends it here as a checkpoint of this space once it is back."
                ),
                false => format!("{stays}."),
            }
        }
    }];
    sentences.extend(continued(&taken_over.from));
    if worktree {
        sentences.push(
            "A rebase or merge in progress there did not come along: the package holds the worktree's commits and files.".to_owned(),
        );
    }
    sentences.join(" ")
}

/// What the agent reads of the copy its worktree continues `from`; none for
/// the package that holds the branch as pushed.
fn continued(from: &ContinuedFrom) -> Option<String> {
    match from {
        ContinuedFrom::Package => None,
        ContinuedFrom::Unchecked { error } => Some(format!(
            "The branch as pushed could not be read ({error}), so the worktree continues from the package; fetch the branch before you push."
        )),
        ContinuedFrom::PushedBranch {
            branch,
            commit,
            kept,
        } => {
            let short = commit.abbreviated(7);
            let pushed = format!(
                "Branch {branch} as pushed holds commits the package lacks, so the worktree continues from its commit {short}."
            );
            Some(match kept {
                Some(kept) => format!(
                    "{pushed} Checkpoint {kept} keeps the package's own commits and files; shoal restore --checkpoint lists it."
                ),
                None => pushed,
            })
        }
    }
}

#[cfg(test)]
mod tests;
