use anyhow::{Result, bail};
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::protocol::{EditFilter, EditMethod, ThreadMethod};
use shoal_protocol::sections::Content;
use shoal_protocol::threads::ThreadNumber;
use shoal_selectors::Section;

use super::super::super::{Manager, scope::Caller};
use super::confined;
use crate::protocol::Operation;

/// The reads of a thread's sections: the edits made for it and the code
/// its posts point at.
pub(super) struct ThreadReads<'a> {
    manager: &'a Manager,
    caller: &'a Caller,
    number: ItemNumber,
}

impl<'a> ThreadReads<'a> {
    pub(super) fn new(manager: &'a Manager, caller: &'a Caller, number: ItemNumber) -> Self {
        Self {
            manager,
            caller,
            number,
        }
    }

    pub(super) async fn section(&self, section: Section) -> Result<Content> {
        let (manager, caller) = (self.manager, self.caller);
        let thread = ThreadNumber::Full(self.number);
        match section {
            Section::Diff => {
                let filter = EditFilter {
                    space: None,
                    thread: Some(thread),
                    since: None,
                };
                let read = EditMethod::EditDiffs { filter };
                let Operation::Edit(EditMethod::EditDiffs { filter }) =
                    confined(manager, caller, read).await?
                else {
                    bail!("the edits' read changed its kind");
                };
                let diffs = manager.coordination.edit_diffs(manager, caller, filter);
                Ok(Content::ThreadDiff {
                    diffs: diffs.await?,
                })
            }
            Section::Code => {
                let read = ThreadMethod::ShowThread { thread };
                let Operation::Thread(ThreadMethod::ShowThread { thread }) =
                    confined(manager, caller, read).await?
                else {
                    bail!("the thread's read changed its kind");
                };
                let thread = manager.coordination.thread(manager, caller, thread).await?;
                let references = thread.posts.iter().flat_map(|post| post.code());
                Ok(Content::Code {
                    references: references.cloned().collect(),
                })
            }
            section @ (Section::Progress
            | Section::Blockers
            | Section::Log
            | Section::Conflicts
            | Section::Edits
            | Section::Checkpoints
            | Section::Files
            | Section::Leases
            | Section::Ports
            | Section::Sims
            | Section::Containers
            | Section::Resources
            | Section::Repos
            | Section::Secrets
            | Section::Catalog
            | Section::History
            | Section::Sessions
            | Section::Usage
            | Section::Permissions
            | Section::Cleanup
            | Section::Config
            | Section::Queue
            | Section::Branches
            | Section::Commits
            | Section::Jobs) => bail!("a thread holds no {section}"),
        }
    }
}
