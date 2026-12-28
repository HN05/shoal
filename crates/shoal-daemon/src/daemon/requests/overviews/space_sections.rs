use anyhow::{Result, bail};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::log::LogFilter;
use shoal_protocol::model::{Checkpoint, Execution};
use shoal_protocol::protocol::EditFilter;
use shoal_protocol::protocol::{ConfigMethod, ConfigTarget, SpaceMethod};
use shoal_protocol::sections::{Content, DiffPage, SectionSummary, Services, SpaceFields};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::status::SpaceStatus;
use shoal_protocol::transcripts::SpaceSessions;
use shoal_selectors::{Kind, LeaseKind, Section};

use super::super::super::{Manager, scope::Caller};
use super::catalog_sections::{CatalogReads, history};
use super::lease_sections::LeaseReads;
use super::{SectionPage, config_files, confined, summarized, unread};
use crate::protocol::Operation;

/// The sections a space's status holds.
const STATUS_SECTIONS: [Section; 6] = [
    Section::Progress,
    Section::Blockers,
    Section::Sessions,
    Section::Usage,
    Section::Permissions,
    Section::Cleanup,
];

/// How many log entries a section shows unless asked for more.
const LOG_ENTRIES: u32 = 20;

/// How many files of a diff a page shows unless asked for more.
pub(super) const DIFF_FILES: usize = 20;

/// The reads of the sections of one space this machine runs. Its status
/// holds several of them, so a read of more than one section reads it
/// once.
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

    pub(super) async fn section(&self, section: Section, page: &SectionPage) -> Result<Content> {
        self.readable().await?;
        match section {
            Section::Progress
            | Section::Blockers
            | Section::Sessions
            | Section::Usage
            | Section::Permissions
            | Section::Cleanup => {
                let (_, held) = self.status_sections().await?;
                let mut held = held.into_iter().filter(|(read, _)| *read == section);
                let (_, content) =
                    (held.next()).ok_or_else(|| anyhow::anyhow!("no {section} in the status"))?;
                content
            }
            Section::Leases
            | Section::Ports
            | Section::Sims
            | Section::Containers
            | Section::Resources
            | Section::Repos
            | Section::Secrets => self.leases(LeaseKind::of(section), page.services).await,
            Section::Catalog => {
                let catalog = CatalogReads::new(self.manager, self.caller, &self.space);
                Ok(Content::Catalog(Box::new(
                    catalog.read(page.entry.as_deref()).await?,
                )))
            }
            Section::History => history(self.manager, self.caller, Some(&self.space), page).await,
            Section::Log => self.log(page.limit.unwrap_or(LOG_ENTRIES)).await,
            Section::Conflicts => self.conflict().await,
            Section::Edits => self.edits().await,
            Section::Checkpoints => self.checkpoints().await,
            Section::Files => Ok(Content::Files {
                files: self.manager.spaces.attached_files(&self.space).await?,
            }),
            Section::Diff => self.diff(page).await,
            Section::Config => {
                let target = ConfigTarget::Space(self.space.clone());
                let method = ConfigMethod::ConfigFiles { target };
                let Operation::Config(ConfigMethod::ConfigFiles { target }) =
                    confined(self.manager, self.caller, method).await?
                else {
                    bail!("the config files' read changed its kind");
                };
                let files = self
                    .manager
                    .repositories
                    .config_files_for(self.manager, target);
                Ok(config_files(self.manager, files.await?))
            }
            Section::Queue
            | Section::Branches
            | Section::Commits
            | Section::Jobs
            | Section::Code => bail!("a {} holds no {section}", Kind::Space.noun()),
        }
    }

    /// The space's own fields and what an overview says of each section
    /// of the space, or why the caller reads none of them.
    pub(super) async fn every_section(&self) -> (Option<SpaceFields>, Vec<SectionSummary>) {
        match self.read_every().await {
            Ok(read) => read,
            Err(error) => (None, unread(Section::of(Kind::Space), &error)),
        }
    }

    /// The space's own fields and what an overview says of each section
    /// of the space, its status read once, refusing a space the caller may
    /// not read.
    pub(super) async fn read_every(&self) -> Result<(Option<SpaceFields>, Vec<SectionSummary>)> {
        self.readable().await?;
        let mut summaries = Vec::new();
        let fields = match self.status_sections().await {
            Ok((own, held)) => {
                summaries.extend(held.into_iter().filter_map(summarized));
                Some(own)
            }
            Err(error) => {
                summaries.extend(unread(&STATUS_SECTIONS, &error));
                None
            }
        };
        for section in Section::of(Kind::Space) {
            if STATUS_SECTIONS.contains(section) {
                continue;
            }
            let content = if *section == Section::Leases {
                self.leases(None, Services::Skipped).await
            } else {
                self.section(*section, &SectionPage::default()).await
            };
            summaries.extend(summarized((*section, content)));
        }
        let order = |summary: &SectionSummary| {
            Section::of(Kind::Space)
                .iter()
                .position(|kind| *kind == summary.section)
        };
        summaries.sort_by_key(order);
        Ok((fields, summaries))
    }

    /// Refuses a space whose sections the caller may not read as its
    /// status, or that another machine runs.
    async fn readable(&self) -> Result<()> {
        self.ensure_here().await?;
        let status = SpaceMethod::SpaceStatus {
            space: self.space.clone(),
        };
        confined(self.manager, self.caller, status).await?;
        Ok(())
    }

    /// Refuses a space this machine no longer runs, such as one that
    /// moved since another machine asked for its sections, rather than
    /// reading its sections as empty.
    async fn ensure_here(&self) -> Result<()> {
        match self.manager.spaces.find_space(&self.id).await? {
            Some(_) => Ok(()),
            None => bail!("the space no longer runs on this machine"),
        }
    }

    /// The space's own fields and the sections its status holds.
    async fn status_sections(&self) -> Result<(SpaceFields, Vec<(Section, Result<Content>)>)> {
        let mut status = (self.manager.spaces)
            .recorded_status(self.manager, &self.space)
            .await?;
        status.tokens = self.manager.usage.latest_turn(&status.space.id).await?;
        let places = self.manager.agents.space_places(self.manager, &self.space);
        let sessions = (self.manager.spaces).space_sessions(self.manager, &self.space);
        let executions = places.await?.executions;
        let fields = SpaceFields::of(&status);
        Ok((fields, held_sections(status, executions, sessions.await)))
    }

    async fn leases(&self, only: Option<LeaseKind>, services: Services) -> Result<Content> {
        let space = self.manager.spaces.space(&self.space).await?;
        let leases = LeaseReads::new(self.manager, self.caller)
            .space(&space, only, services)
            .await?;
        Ok(Content::Leases(Box::new(leases)))
    }

    async fn log(&self, limit: u32) -> Result<Content> {
        let method = SpaceMethod::SpaceLog {
            space: Some(self.space.clone()),
            filter: LogFilter::Entries,
            limit,
        };
        confined(self.manager, self.caller, method).await?;
        let entries = self
            .manager
            .log(Some(&self.space), LogFilter::Entries, limit);
        Ok(Content::Log {
            entries: entries.await?,
        })
    }

    /// A space without a worktree has no branch to conflict.
    async fn conflict(&self) -> Result<Content> {
        let space = self.manager.spaces.find_space(&self.id).await?;
        if space.is_none_or(|space| space.worktree().is_none()) {
            return Ok(Content::Conflicts { check: None });
        }
        let check = (self.manager.spaces).check_conflicts(self.manager, &self.space, None);
        Ok(Content::Conflicts {
            check: Some(check.await?),
        })
    }

    /// A space without a worktree has no changes.
    async fn diff(&self, page: &SectionPage) -> Result<Content> {
        let space = self.manager.spaces.find_space(&self.id).await?;
        if space.is_none_or(|space| space.worktree().is_none()) {
            return Ok(Content::Diff(Box::new(DiffPage::of("", None, 0))));
        }
        let patch = (self.manager.spaces).worktree_patch(self.manager, &self.space);
        let limit = page.limit.map_or(DIFF_FILES, |limit| limit as usize);
        let page = DiffPage::of(&patch.await?, page.after.as_deref(), limit);
        Ok(Content::Diff(Box::new(page)))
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
        Ok(Content::Edits {
            edits: edits.await?,
        })
    }

    async fn checkpoints(&self) -> Result<Content> {
        let read = |after| self.manager.spaces.checkpoints(&self.space, after);
        Ok(Content::Checkpoints {
            checkpoints: every_checkpoint(read).await?,
        })
    }
}

/// The sections `status` holds, where a failed read of its agents'
/// `sessions` leaves only the session section unread.
fn held_sections(
    status: SpaceStatus,
    executions: Vec<Execution>,
    sessions: Result<SpaceSessions>,
) -> Vec<(Section, Result<Content>)> {
    let (sessions, mut unread) = match sessions {
        Ok(sessions) => (sessions, None),
        Err(error) => (SpaceSessions::default(), Some(error)),
    };
    (Content::of_status(status, executions, sessions).into_iter())
        .map(|content| {
            let section = content.section();
            match unread.take_if(|_| section == Section::Sessions) {
                Some(error) => (section, Err(error)),
                None => (section, Ok(content)),
            }
        })
        .collect()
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
