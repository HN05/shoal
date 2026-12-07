//! The records of spaces' links, for the tests whose spaces link nothing.
use std::collections::HashSet;

use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{LinkedItem, Relation, SpaceLinks};
use shoal_store::State;
use shoal_store::among::Among;

use crate::daemon::{Dropped, LinkRecords};

/// Spaces that link no issue, PR or CI run.
pub(crate) struct NothingLinked;

impl LinkRecords for NothingLinked {
    fn space_links(&self, _: &State, _: &SpaceId) -> Result<SpaceLinks> {
        Ok(Default::default())
    }

    fn assigned_items(
        &self,
        _: &State,
        _: &SpaceId,
        _: Option<shoal_forge_types::items::link::ItemKind>,
    ) -> Result<Vec<ItemRef>> {
        Ok(Default::default())
    }

    fn recorded_items(
        &self,
        state: &State,
        id: &SpaceId,
        relation: Relation,
    ) -> Result<Vec<LinkedItem>> {
        LinkRecords::recorded_items(&Absent, state, id, relation)
    }

    fn relate_assigned_prs(&self, _: &shoal_store::Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn with_assigned_issues(&self, _: &State, _: &Among) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
    }

    fn awaiting_merge_runs(&self, _: &State, _: &Among) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
    }

    fn watching_prs(&self, _: &State, _: &Among) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
    }

    fn remove_issue_links(&self, _: &State, _: &SpaceId) -> Result<(Vec<Dropped>, Vec<ItemRef>)> {
        Ok(Default::default())
    }
}

/// Spaces that are each assigned an issue, and link nothing else.
pub(crate) struct AssignedIssue;

impl LinkRecords for AssignedIssue {
    fn space_links(&self, state: &State, id: &SpaceId) -> Result<SpaceLinks> {
        NothingLinked.space_links(state, id)
    }

    fn assigned_items(
        &self,
        state: &State,
        id: &SpaceId,
        kind: Option<shoal_forge_types::items::link::ItemKind>,
    ) -> Result<Vec<ItemRef>> {
        NothingLinked.assigned_items(state, id, kind)
    }

    fn recorded_items(
        &self,
        state: &State,
        id: &SpaceId,
        relation: Relation,
    ) -> Result<Vec<LinkedItem>> {
        NothingLinked.recorded_items(state, id, relation)
    }

    fn relate_assigned_prs(&self, _: &shoal_store::Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn with_assigned_issues(&self, _: &State, among: &Among) -> Result<HashSet<SpaceId>> {
        Ok(among.ids().iter().cloned().collect())
    }

    fn awaiting_merge_runs(&self, _: &State, _: &Among) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
    }

    fn watching_prs(&self, _: &State, _: &Among) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
    }

    fn remove_issue_links(&self, _: &State, _: &SpaceId) -> Result<(Vec<Dropped>, Vec<ItemRef>)> {
        Ok(Default::default())
    }
}

/// Spaces that each have one PR assigned, until a branch change relates
/// their assigned PRs.
pub(crate) struct AssignedPull {
    pub(crate) pull: ItemRef,
    pub(crate) related: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl AssignedPull {
    fn linked(&self) -> LinkedItem {
        LinkedItem {
            url: self.pull.clone(),
            title: None,
        }
    }

    fn is_related(&self) -> bool {
        self.related.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl LinkRecords for AssignedPull {
    fn space_links(&self, _: &State, _: &SpaceId) -> Result<SpaceLinks> {
        let mut links = SpaceLinks::default();
        match self.is_related() {
            true => links.related.push(self.linked()),
            false => links.prs.push(self.linked()),
        }
        Ok(links)
    }

    fn assigned_items(
        &self,
        _: &State,
        _: &SpaceId,
        _: Option<shoal_forge_types::items::link::ItemKind>,
    ) -> Result<Vec<ItemRef>> {
        Ok((!self.is_related())
            .then(|| self.pull.clone())
            .into_iter()
            .collect())
    }

    fn recorded_items(
        &self,
        state: &State,
        id: &SpaceId,
        relation: Relation,
    ) -> Result<Vec<LinkedItem>> {
        LinkRecords::recorded_items(&Absent, state, id, relation)
    }

    fn relate_assigned_prs(&self, _: &shoal_store::Write<'_>, _: &SpaceId) -> Result<()> {
        (self.related).store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    fn with_assigned_issues(&self, _: &State, _: &Among) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
    }

    fn awaiting_merge_runs(&self, _: &State, _: &Among) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
    }

    fn watching_prs(&self, _: &State, _: &Among) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
    }

    fn remove_issue_links(&self, _: &State, _: &SpaceId) -> Result<(Vec<Dropped>, Vec<ItemRef>)> {
        Ok(Default::default())
    }
}
