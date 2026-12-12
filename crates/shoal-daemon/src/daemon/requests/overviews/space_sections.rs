use anyhow::{Result, bail};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::log::LogFilter;
use shoal_protocol::model::Checkpoint;
use shoal_protocol::protocol::EditFilter;
use shoal_protocol::sections::Content;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{Kind, Section};

use super::super::super::{Manager, scope::Caller};

/// How many log entries a section shows unless asked for more.
const LOG_ENTRIES: u32 = 20;

/// The reads of one space's sections. Its status holds several of them,
/// so a read of more than one section reads it once.
pub(super) struct SpaceReads<'a> {
    manager: &'a Manager,
    caller: &'a Caller,
    id: SpaceId,
    space: SpaceSelector,
}

impl<'a> SpaceReads<'a> {
    pub(super) fn new(manager: &'a Manager, caller: &'a Caller, id: &SpaceId) -> Self {
        Self {
            manager,
            caller,
            id: id.clone(),
            space: SpaceSelector::id(id),
        }
    }

    pub(super) async fn section(&self, section: Section, limit: Option<u32>) -> Result<Content> {
        self.ensure_here().await?;
        match section {
            Section::Progress
            | Section::Blocker
            | Section::Lease
            | Section::Usage
            | Section::Permission
            | Section::Cleanup => {
                let held = self.status_sections().await?.into_iter();
                let mut held = held.filter(|content| content.section() == section);
                held.next()
                    .ok_or_else(|| anyhow::anyhow!("no {section} in the status"))
            }
            Section::Log => self.log(limit.unwrap_or(LOG_ENTRIES)).await,
            Section::Conflict => self.conflict().await,
            Section::Edit => self.edits().await,
            Section::Checkpoint => self.checkpoints().await,
            Section::File => Ok(Content::File {
                files: self.manager.spaces.attached_files(&self.space).await?,
            }),
            Section::Session => Ok(Content::Session {
                sessions: (self.manager.spaces)
                    .space_sessions(self.manager, &self.space)
                    .await?,
            }),
            Section::Diff | Section::Config => {
                bail!("Shoal does not read a space's {section} yet")
            }
            Section::Queue
            | Section::Label
            | Section::Branch
            | Section::Commit
            | Section::Job
            | Section::Code => bail!("a {} holds no {section}", Kind::Space.noun()),
        }
    }

    /// Every section of the space, its status read once.
    pub(super) async fn every_section(&self) -> Vec<(Section, Result<Content>)> {
        if let Err(error) = self.ensure_here().await {
            let unread = |section: &Section| (*section, Err(anyhow::anyhow!("{error:#}")));
            return Section::of(Kind::Space).iter().map(unread).collect();
        }
        let mut sections = Vec::new();
        match self.status_sections().await {
            Ok(held) => sections.extend(
                held.into_iter()
                    .map(|content| (content.section(), Ok(content))),
            ),
            Err(error) => sections.push((Section::Progress, Err(error))),
        }
        for section in Section::of(Kind::Space) {
            if sections.iter().any(|(read, _)| read == section) {
                continue;
            }
            sections.push((*section, self.section(*section, None).await));
        }
        let order = |section: &Section| {
            Section::of(Kind::Space)
                .iter()
                .position(|kind| kind == section)
        };
        sections.sort_by_key(|(section, _)| order(section));
        sections
    }

    /// Refuses a space another machine runs, whose records this machine
    /// does not keep, rather than reading its sections as empty.
    async fn ensure_here(&self) -> Result<()> {
        match self.manager.spaces.find_space(&self.id).await? {
            Some(_) => Ok(()),
            None => bail!(
                "{} runs on another machine, whose sections this machine does not read",
                self.space
            ),
        }
    }

    async fn status_sections(&self) -> Result<Vec<Content>> {
        let mut status = (self.manager.spaces)
            .space_status(self.manager, &self.space)
            .await?;
        status.tokens = self.manager.usage.latest_turn(status.space.id()).await?;
        let places = self.manager.agents.space_places(self.manager, &self.space);
        Ok(Content::of_status(status, places.await?.executions))
    }

    async fn log(&self, limit: u32) -> Result<Content> {
        let entries = self
            .manager
            .log(Some(&self.space), LogFilter::Entries, limit);
        Ok(Content::Log {
            entries: entries.await?,
        })
    }

    /// A chat has no branch to conflict.
    async fn conflict(&self) -> Result<Content> {
        let space = self.manager.spaces.find_space(&self.id).await?;
        if space.is_none_or(|space| space.is_chat()) {
            return Ok(Content::Conflict { check: None });
        }
        let check = (self.manager.spaces).check_conflicts(self.manager, &self.space, None);
        Ok(Content::Conflict {
            check: Some(check.await?),
        })
    }

    async fn edits(&self) -> Result<Content> {
        let filter = EditFilter {
            space: Some(self.space.clone()),
            thread: None,
            since: None,
        };
        let edits = self
            .manager
            .coordination
            .edits(self.manager, self.caller, filter);
        Ok(Content::Edit {
            edits: edits.await?,
        })
    }

    async fn checkpoints(&self) -> Result<Content> {
        let read = |after| self.manager.spaces.checkpoints(&self.space, after);
        Ok(Content::Checkpoint {
            checkpoints: every_checkpoint(read).await?,
        })
    }
}

/// Every checkpoint `read` lists page by page, oldest first, each page
/// after the last checkpoint of the one before; none for a space without
/// any to restore.
async fn every_checkpoint<F, Fut>(read: F) -> Result<Vec<Checkpoint>>
where
    F: Fn(Option<CheckpointNumber>) -> Fut,
    Fut: Future<Output = Result<Option<Vec<Checkpoint>>>>,
{
    let mut checkpoints: Vec<Checkpoint> = Vec::new();
    loop {
        let after = checkpoints.last().map(|checkpoint| checkpoint.number);
        match read(after).await? {
            Some(page) if !page.is_empty() => checkpoints.extend(page),
            Some(_) | None => return Ok(checkpoints),
        }
    }
}

#[cfg(test)]
mod tests;
