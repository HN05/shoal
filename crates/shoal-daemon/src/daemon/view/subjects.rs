//! Which records each subject derived last, and which subjects show each
//! space's name and each worktree, which tell the view what a change
//! removes and what a change of a space's name or of a worktree derives
//! again.
use std::collections::{BTreeSet, HashMap};

use std::path::PathBuf;

use shoal_ids::{space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_protocol::subscriptions::changes::{Affected, Change, Member};
use shoal_protocol::subscriptions::records::RecordKey;

use super::derive::Derived;

/// What a subject's records show of others.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Shown {
    Name(SpaceId),
    Worktree(WorktreeId),
    File(PathBuf),
    Thread(i64),
}

#[derive(Default)]
pub(super) struct Subjects {
    keys: HashMap<Affected, Vec<RecordKey>>,
    shown: HashMap<Affected, Vec<Shown>>,
    showing: HashMap<Shown, BTreeSet<Affected>>,
}

impl Subjects {
    /// The subjects to derive again for `affected`: each named, the space's
    /// records and every subject that shows its name for
    /// [`Affected::Members`], and every subject that shows the worktree or
    /// the file for [`Affected::Worktree`] and [`Affected::File`].
    pub fn expand(&self, affected: impl IntoIterator<Item = Affected>) -> BTreeSet<Affected> {
        let mut subjects = BTreeSet::new();
        for affected in affected {
            match affected {
                Affected::Members(space) => {
                    subjects.extend(self.showing(&Shown::Name(space.clone())));
                    subjects.insert(Affected::Space(space));
                }
                Affected::Worktree(worktree) => {
                    subjects.extend(self.showing(&Shown::Worktree(worktree)));
                }
                Affected::File(path) => subjects.extend(self.showing(&Shown::File(path))),
                subject => {
                    subjects.insert(subject);
                }
            }
        }
        subjects
    }

    /// Record what `subject` derived now, and return the changes that make
    /// the records it derived before what it derives now.
    pub fn replace(&mut self, subject: Affected, derived: Derived) -> Vec<Change> {
        let Derived {
            members,
            names,
            worktrees,
            files,
            threads,
        } = derived;
        let keys: Vec<RecordKey> = members.iter().map(|member| member.record.key()).collect();
        let gone = (self.keys.remove(&subject).unwrap_or_default().into_iter())
            .filter(|key| !keys.contains(key))
            .map(Change::Remove);
        let mut changes: Vec<Change> = gone.collect();
        changes.extend(
            members
                .into_iter()
                .map(|member| Change::Put(Box::new(member))),
        );
        let shown = (names.into_iter().map(Shown::Name))
            .chain(worktrees.into_iter().map(Shown::Worktree))
            .chain(files.into_iter().map(Shown::File))
            .chain(threads.into_iter().map(Shown::Thread))
            .collect();
        self.show(&subject, shown);
        if !keys.is_empty() {
            self.keys.insert(subject, keys);
        }
        changes
    }

    /// The subjects that show the number of the thread `id`.
    pub fn showing_thread(&self, id: i64) -> impl Iterator<Item = Affected> + use<'_> {
        self.showing(&Shown::Thread(id))
    }

    fn showing(&self, shown: &Shown) -> impl Iterator<Item = Affected> + use<'_> {
        self.showing.get(shown).into_iter().flatten().cloned()
    }

    fn show(&mut self, subject: &Affected, shown: Vec<Shown>) {
        for before in self.shown.remove(subject).unwrap_or_default() {
            if let Some(showing) = self.showing.get_mut(&before) {
                showing.remove(subject);
                if showing.is_empty() {
                    self.showing.remove(&before);
                }
            }
        }
        if shown.is_empty() {
            return;
        }
        for each in &shown {
            self.showing
                .entry(each.clone())
                .or_default()
                .insert(subject.clone());
        }
        self.shown.insert(subject.clone(), shown);
    }
}

/// The members of `derived`, every subject's.
pub(super) fn members(derived: &[(Affected, Derived)]) -> impl Iterator<Item = &Member> {
    derived.iter().flat_map(|(_, derived)| &derived.members)
}
