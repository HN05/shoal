use std::collections::HashMap;

use anyhow::Result;
use shoal_coordination::edits::records::EditBodies;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_protocol::subscriptions::changes::{Affected, Member};
use shoal_protocol::subscriptions::records::{Record, ReportedSessions, SpaceRecord};
use shoal_store::Read;
use std::path::{Path, PathBuf};

use shoal_protocol::threads::Thread;
use shoal_spaces::SpaceReader;

use crate::model::Space;

#[derive(Default)]
pub(super) struct Derived {
    pub members: Vec<Member>,
    pub names: Vec<SpaceId>,
    pub worktrees: Vec<WorktreeId>,
    pub files: Vec<PathBuf>,
    pub threads: Vec<i64>,
}

impl Derived {
    fn add(&mut self, record: Record, spaces: Vec<SpaceId>) -> Result<()> {
        self.names.extend(spaces.iter().cloned());
        named_spaces(&serde_json::to_value(&record)?, &mut self.names);
        self.members.push(Member { record, spaces });
        Ok(())
    }
}

fn named_spaces(value: &serde_json::Value, names: &mut Vec<SpaceId>) {
    match value {
        serde_json::Value::Object(fields) => {
            if let (Some(serde_json::Value::String(id)), true) =
                (fields.get("id"), fields.contains_key("name"))
            {
                names.push(SpaceId::from(id.clone()));
            }
            if let Some(serde_json::Value::String(id)) = fields.get("space_id") {
                names.push(SpaceId::from(id.clone()));
            }
            fields.values().for_each(|field| named_spaces(field, names));
        }
        serde_json::Value::Array(items) => items.iter().for_each(|item| named_spaces(item, names)),
        _ => {}
    }
}

pub(super) struct Deriving<'a> {
    pub spaces: &'a SpaceReader,
    pub read: &'a Read<'a>,
    pub bodies: &'a mut HashMap<i64, EditBodies>,
}

impl Deriving<'_> {
    pub fn subject(&mut self, subject: &Affected) -> Result<Derived> {
        match subject {
            Affected::Repository(id) => self.repository(id),
            Affected::Space(id) => self.space(id),
            Affected::Members(id) => anyhow::bail!("the members of space {id} are no subject"),
            Affected::Worktree(id) => anyhow::bail!("worktree {id} is no subject"),
            Affected::File(path) => anyhow::bail!("file {} is no subject", path.display()),
            Affected::Thread(id) => self.thread(*id),
            Affected::Approval(key) => self.approval(key),
            Affected::Alert(id) => self.alert(*id),
        }
    }

    pub fn everything(&mut self) -> Result<Vec<(Affected, Derived)>> {
        let state = self.read.state();
        let mut everything = Vec::new();
        for repository in shoal_store::repositories(state) {
            let id = repository.id.clone();
            everything.push((Affected::Repository(id.clone()), self.repository(&id)?));
        }
        for space in self.spaces.spaces(self.read)? {
            let id = space.id.clone();
            everything.push((Affected::Space(id), self.space_records(space)?));
        }
        for id in shoal_coordination::threads::shown_ids(state) {
            everything.push((Affected::Thread(id), self.thread(id)?));
        }
        for key in shoal_coordination::approvals::shown_keys(state) {
            let derived = self.approval(&key)?;
            everything.push((Affected::Approval(key), derived));
        }
        for kept in shoal_daemon_base::alerts::records(state) {
            everything.push((Affected::Alert(kept.id), self.alert(kept.id)?));
        }
        Ok(everything)
    }

    fn repository(&self, id: &RepositoryId) -> Result<Derived> {
        let mut derived = Derived::default();
        if let Some(repository) = shoal_store::repository(self.read.state(), id) {
            derived.add(Record::Repository(repository), Vec::new())?;
        }
        Ok(derived)
    }

    fn space(&self, id: &SpaceId) -> Result<Derived> {
        match self.spaces.space(self.read, id)? {
            Some(space) => self.space_records(space),
            None => Ok(Derived::default()),
        }
    }

    fn space_records(&self, space: Space) -> Result<Derived> {
        let state = self.read.state();
        let mut derived = Derived::default();
        let id = space.id.clone();
        let sessions = self.spaces.sessions(state, &id)?;
        let links = super::links::space_links(state, &space);
        let agent = super::agents::activity(state, &space)?;
        derived.worktrees.extend(shown_worktrees(&space));
        derived.threads.extend(counted_findings(state, &space));
        let working_for = shoal_coordination::edits::current_local_thread(state, &id);
        derived.threads.extend(working_for);
        let record = SpaceRecord { space, agent };
        derived.add(Record::Space(Box::new(record)), vec![id.clone()])?;
        let sessions = ReportedSessions {
            space_id: id.clone(),
            sessions,
        };
        derived.add(Record::Sessions(sessions), vec![id.clone()])?;
        for link in links {
            derived.add(Record::Link(Box::new(link)), vec![id.clone()])?;
        }
        Ok(derived)
    }

    fn thread(&mut self, id: i64) -> Result<Derived> {
        let mut bodies = self.bodies.remove(&id).unwrap_or_default();
        let shown = shoal_coordination::threads::shown(self.read, id, &mut bodies)?;
        let mut derived = Derived::default();
        let Some((thread, parties)) = shown else {
            let parties = shoal_coordination::threads::shown_parties(self.read.state(), id);
            derived.names.extend(parties);
            return Ok(derived);
        };
        bodies.keep_used();
        self.bodies.insert(id, bodies);
        derived
            .names
            .extend(thread.edits.iter().map(|entry| entry.space.id.clone()));
        derived.files.extend(sent_files(&thread));
        derived
            .threads
            .extend(shown_threads(self.read.state(), &thread));
        derived.add(Record::Thread(Box::new(thread)), parties)?;
        Ok(derived)
    }

    fn approval(&self, key: &str) -> Result<Derived> {
        let mut derived = Derived::default();
        if let Some((request, spaces)) = shoal_coordination::approvals::shown(self.read, key)? {
            derived.add(Record::Approval(Box::new(request)), spaces)?;
        }
        Ok(derived)
    }

    fn alert(&self, id: i64) -> Result<Derived> {
        let mut derived = Derived::default();
        let state = self.read.state();
        for received in shoal_daemon_base::alerts::receipts(state, id) {
            let alert = shoal_daemon_base::alerts::shown_alert(state, &received);
            derived.files.extend(received.attachments().iter().cloned());
            let spaces = received.recipient().cloned().into_iter().collect();
            derived.add(Record::Alert(alert), spaces)?;
        }
        Ok(derived)
    }
}

fn shown_worktrees(space: &Space) -> Vec<WorktreeId> {
    let own = space.workdir.worktree().map(|worktree| worktree.id.clone());
    let accessed = space
        .accesses
        .iter()
        .map(|access| access.worktree.id.clone());
    let stack = space.worktree().into_iter().flat_map(|worktree| {
        (worktree.base_worktree.iter())
            .chain(&worktree.stacked_worktrees)
            .map(|stacked| stacked.worktree.id.clone())
    });
    own.into_iter().chain(accessed).chain(stack).collect()
}

fn counted_findings(state: &shoal_store::State, space: &Space) -> Vec<i64> {
    let review = space
        .worktree()
        .and_then(|worktree| worktree.latest_review.as_ref());
    review.map_or_else(Vec::new, |review| {
        let opened = shoal_coordination::threads::findings_of_review(state, review.id);
        let reopened = shoal_reviews::store::reopened_threads(state, review.id);
        opened.into_iter().chain(reopened).collect()
    })
}

fn sent_files(thread: &Thread) -> Vec<PathBuf> {
    let files = thread.posts.iter().flat_map(|post| &post.files);
    let kept = files.filter_map(|file| file.copy.path());
    kept.map(Path::to_path_buf).collect()
}

fn shown_threads(state: &shoal_store::State, thread: &Thread) -> Vec<i64> {
    let edits = thread.posts.iter().flat_map(|post| &post.edits);
    let numbers = edits.filter_map(|diff| diff.edit.thread);
    let threads = numbers.filter_map(|number| {
        shoal_store::thread_numbers::numbered(state, number.space, number.item)
    });
    threads.map(|numbered| numbered.id).collect()
}
