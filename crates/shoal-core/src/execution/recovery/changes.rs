use shoal_refs::BranchName;

use super::{Copied, HandoffBrief, LastSession};
use crate::model::Space;
use crate::subject::{IssueFields, Subject};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    HandedOver(HandoffBrief),
    /// The same tool goes on from its session in another mode.
    ChangedMode(HandoffBrief),
    Converted,
    Copied(Copied),
    Moved,
}

impl Change {
    pub fn of(last: &LastSession) -> Option<Self> {
        if let Some(brief) = &last.handoff {
            let brief = brief.clone();
            return Some(match last.converted {
                true => Self::ChangedMode(brief),
                false => Self::HandedOver(brief),
            });
        }
        if last.converted {
            return Some(Self::Converted);
        }
        if let Some(copied) = last.copied {
            return Some(Self::Copied(copied));
        }
        last.moved.then_some(Self::Moved)
    }

    /// A moved space's session is not here to fork, and a handoff's new tool
    /// cannot read it.
    pub fn forks(&self) -> bool {
        !matches!(self, Self::Moved | Self::HandedOver(_))
    }

    pub fn told(
        &self,
        space: &Space,
        forked: bool,
        mid_turn: bool,
        handoff: Option<&str>,
    ) -> Subject {
        let mut text = match self {
            Self::HandedOver(brief) => format!("{}\n\n{}", brief.told, place(space)),
            Self::ChangedMode(brief) => changed_mode_prompt(brief, space, forked),
            Self::Converted => converted_prompt(space, forked),
            Self::Copied(copied) => copied_prompt(space, *copied, forked, mid_turn),
            Self::Moved => moved_prompt(space, mid_turn),
        };
        if let Some(handoff) = handoff {
            text.push_str("\n\n");
            text.push_str(handoff);
        }
        Subject {
            text,
            prompt: None,
            issue: IssueFields::linked(&space.links),
        }
    }
}

fn changed_mode_prompt(brief: &HandoffBrief, space: &Space, forked: bool) -> String {
    let session = match forked {
        true => "This conversation continues the earlier one.",
        false => {
            "The earlier session is not available here: read the space's linked issue to see where the work stands."
        }
    };
    format!("{} {} {session}", brief.told, place(space))
}

/// Read at launch, since the space may move after its agent's brief was saved.
fn place(space: &Space) -> String {
    let path = space.workdir.path().display();
    match space.worktree() {
        Some(worktree) => format!(
            "You work in its worktree at {path}, on branch {}.",
            worktree.branch().map(BranchName::as_str).unwrap_or("-")
        ),
        None => format!("You work in {path}."),
    }
}

fn converted_prompt(space: &Space, forked: bool) -> String {
    let path = space.workdir.path().display();
    let (mut prompt, before) = match space.worktree() {
        Some(worktree) => (
            format!(
                "Shoal converted this chat into a workspace. You now work in its worktree at {path} on branch {}.",
                worktree.branch().map(BranchName::as_str).unwrap_or("-"),
            ),
            "chat",
        ),
        None => (
            format!(
                "Shoal converted this workspace into a chat. You now work in the repository's checkout at {path}. The workspace's worktree is gone; its branch stays, and shoal restore brings its files back from the checkpoint Shoal kept."
            ),
            "workspace",
        ),
    };
    prompt.push_str(&if forked {
        format!(" This conversation continues the {before}'s.")
    } else {
        format!(
            " The {before}'s session is not available here: read the space's linked issue to see where the work stands."
        )
    });
    prompt
}

fn copied_prompt(space: &Space, copied: Copied, forked: bool, mid_turn: bool) -> String {
    let mut prompt = match (copied.held_elsewhere, space.worktree()) {
        (true, _) => {
            "Shoal restored this space while another space holds its agent's session.".to_owned()
        }
        (false, Some(_)) => "Shoal copied this workspace from another onto a branch of its own; the original keeps running with its branch and PRs.".to_owned(),
        (false, None) => {
            "Shoal copied this chat from another; the original keeps running.".to_owned()
        }
    };
    prompt.push_str(if forked {
        " This conversation is a fork of its agent's, which continues there separately."
    } else {
        " Its agent's session is not available here."
    });
    if copied.earlier_files {
        prompt.push_str(" The files come from an earlier checkpoint than the conversation, which describes work they do not contain: check them before you act on what you remember.");
    }
    let read = match space.worktree() {
        Some(_) => "its linked issue, its commits and its uncommitted changes",
        None => "its linked issue",
    };
    prompt.push(' ');
    prompt.push_str(&where_it_stands(read, mid_turn));
    prompt
}

fn moved_prompt(space: &Space, mid_turn: bool) -> String {
    let read = match space.worktree() {
        Some(_) => "its linked issue and PRs, its commits and its uncommitted changes",
        None => "its linked issue",
    };
    format!(
        "Shoal moved this space, and your earlier session is not available here. {}",
        where_it_stands(read, mid_turn)
    )
}

fn where_it_stands(read: &str, mid_turn: bool) -> String {
    match mid_turn {
        true => format!(
            "Continue working on the unfinished assignment: read {read} to see where it stands."
        ),
        false => format!("Read {read} to see where the work stands."),
    }
}

#[cfg(test)]
mod tests;
