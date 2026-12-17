use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::SpaceRef,
    removal::{RemovalCheck, SpaceRemovalCheck, UnsavedWork},
};

/// What removing a space takes, as the daemon's check showed it. A removal
/// names the unsaved work of that check, so the daemon refuses to delete
/// work that appeared since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    pub space: SpaceId,
    pub losses: Vec<String>,
    /// Git's status lines of the files the removal deletes.
    pub changed_files: Vec<String>,
    pub unsaved: UnsavedWork,
    /// The space is a start that waits in the hub's pool, which holds
    /// nothing else of it.
    pub pooled: bool,
}

const SHOWN_FILES: usize = 8;

impl Removal {
    pub fn of(check: &SpaceRemovalCheck) -> Self {
        let worktree = check.worktree.as_ref();
        Self {
            space: check.space.id.clone(),
            losses: losses(check),
            changed_files: worktree.map(changed_files).unwrap_or_default(),
            unsaved: UnsavedWork::confirming(check),
            pooled: false,
        }
    }

    /// The removal of a start that waits in the hub's pool. It takes no
    /// space below: one the start creates once the hub admits it was never
    /// shown, so the daemon refuses the removal instead.
    pub fn of_pooled(space: SpaceId) -> Self {
        Self {
            space,
            losses: vec!["Takes its start out of the hub's pool.".to_owned()],
            changed_files: Vec::new(),
            unsaved: UnsavedWork::taking(Vec::new()),
            pooled: true,
        }
    }
}

fn losses(check: &SpaceRemovalCheck) -> Vec<String> {
    let disposable = check.space.disposable;
    let mut lines = spaces_below(check);
    if let Some(worktree) = &check.worktree {
        lines.extend(disowned(worktree).filter(|_| !disposable));
        lines.extend(unsaved_work(worktree));
    }
    if !disposable {
        lines.extend(holds(check));
    }
    lines.push(match disposable {
        true => "Stops its agent. A disposable thread keeps no record to restore.".to_owned(),
        false => "Stops its agent. `shoal restore` brings the thread back.".to_owned(),
    });
    lines
}

/// The spaces the removal takes with the one it names. Below a disposable
/// space, whose removal loses nothing that counts, a disposable one is
/// left out.
fn spaces_below(check: &SpaceRemovalCheck) -> Vec<String> {
    let (gone, kept): (Vec<&SpaceRef>, Vec<&SpaceRef>) =
        (check.children.iter()).partition(|child| check.disposable_children.contains(&child.id));
    let names = |spaces: &[&SpaceRef]| -> String {
        let names: Vec<&str> = spaces.iter().map(|space| space.name.as_str()).collect();
        names.join(", ")
    };
    let mut lines = Vec::new();
    if !kept.is_empty() {
        lines.push(format!(
            "Removes the threads below it first, whatever their work or holds: {}.",
            names(&kept)
        ));
    }
    if !gone.is_empty() && !check.space.disposable {
        lines.push(format!(
            "Removes the disposable threads below it, which keep no record to restore: {}.",
            names(&gone)
        ));
    }
    lines
}

fn disowned(worktree: &RemovalCheck) -> Option<String> {
    worktree.disowned.then(|| {
        "Git no longer knows its worktree, so files left there that differ from its branch \
         count as uncommitted. The branch stays."
            .to_owned()
    })
}

fn unsaved_work(worktree: &RemovalCheck) -> Vec<String> {
    let unsaved = worktree.unsaved_work();
    if unsaved.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<String> = (unsaved.iter())
        .map(|work| format!("Deletes {work}."))
        .collect();
    lines.push(match !worktree.dirty || worktree.unsaved_files_archived {
        true => "`shoal restore` brings them back until the checkpoint expires.".to_owned(),
        false => "The checkpoint cannot keep the uncommitted files, which include a repository \
                  or a changed submodule, so nothing restores them."
            .to_owned(),
    });
    lines
}

fn holds(check: &SpaceRemovalCheck) -> Option<String> {
    let holds: Vec<String> = (check.space.holds.iter())
        .map(|hold| match &hold.reason {
            Some(reason) => format!("{} ({reason})", hold.name),
            None => hold.name.clone(),
        })
        .collect();
    (!holds.is_empty()).then(|| format!("Releases its holds: {}.", holds.join(", ")))
}

fn changed_files(worktree: &RemovalCheck) -> Vec<String> {
    let files = &worktree.changed_files;
    let mut lines: Vec<String> = files.iter().take(SHOWN_FILES).cloned().collect();
    let omitted = files.len() - lines.len() + worktree.changed_files_omitted;
    if omitted > 0 {
        lines.push(format!("… {omitted} more"));
    }
    lines
}

#[cfg(test)]
mod tests;
