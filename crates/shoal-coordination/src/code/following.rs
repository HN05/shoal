//! Following references, and the lines of edits, as their code changes.
//! A read that finds a file differs from the version a reference or edit
//! was last followed to maps its lines through a diff of that version
//! against the file now, and records where they went, so each step stays
//! small and exact. A file renamed whole is found where it went; code gone
//! from its file leaves it outdated.
use crate::{Coordination, daemon::Daemon};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::references::Reference;
use shoal_protocol::{
    code::{self, CodeAt, CodeRef, CodeState, Lines},
    edits::Edit,
    threads::Thread,
};
use shoal_refs::CommitId;
use shoal_store::Write;

use super::{kept_text, records};
use crate::edits::records::EditStep;
use crate::{git, model::Workspace, state::WorkspaceState};

/// Where a reference or edit went, and what became of its code.
struct Step {
    latest: CodeAt,
    state: CodeState,
}

/// What follows code: a reference a post makes, or an edit's lines.
pub trait Followed: Send + Sync {
    /// The space whose worktree it is in.
    fn space(&self) -> &SpaceId;
    /// HEAD when it was made, from which a rename is found.
    fn commit(&self) -> Option<&CommitId>;
    fn latest(&self) -> &CodeAt;
    fn state(&self) -> CodeState;
    /// Its record, which a step moves.
    fn row(&self) -> Row;
    fn moved(&mut self, latest: CodeAt, state: CodeState);
}

/// The record of something that follows code.
#[derive(Debug, Clone)]
pub enum Row {
    Reference(i64),
    Edit { space: SpaceId, number: u32 },
}

impl Followed for CodeRef {
    fn space(&self) -> &SpaceId {
        &self.space.id
    }

    fn commit(&self) -> Option<&CommitId> {
        self.commit.as_ref()
    }

    fn latest(&self) -> &CodeAt {
        &self.latest
    }

    fn state(&self) -> CodeState {
        self.state
    }

    fn row(&self) -> Row {
        Row::Reference(self.id)
    }

    fn moved(&mut self, latest: CodeAt, state: CodeState) {
        (self.latest, self.state) = (latest, state);
    }
}

impl Followed for Edit {
    fn space(&self) -> &SpaceId {
        &self.space.id
    }

    fn commit(&self) -> Option<&CommitId> {
        self.commit.as_ref()
    }

    fn latest(&self) -> &CodeAt {
        &self.latest
    }

    fn state(&self) -> CodeState {
        self.state
    }

    fn row(&self) -> Row {
        Row::Edit {
            space: self.space.id.clone(),
            number: self.number,
        }
    }

    fn moved(&mut self, latest: CodeAt, state: CodeState) {
        (self.latest, self.state) = (latest, state);
    }
}

impl Coordination {
    /// `threads` with the references and edits their posts point at in
    /// each ready worktree followed to their code now.
    pub(crate) async fn follow_code(&self, daemon: &dyn Daemon, threads: &mut [Thread]) {
        let posts = threads
            .iter_mut()
            .flat_map(|thread| thread.posts.iter_mut());
        let mut followed: Vec<&mut dyn Followed> = Vec::new();
        for post in posts {
            let code = post.references.iter_mut().filter_map(Reference::code_mut);
            followed.extend(code.map(|code| code as &mut dyn Followed));
            let edits = post.edits.iter_mut().map(|diff| &mut diff.edit);
            followed.extend(edits.map(|edit| edit as &mut dyn Followed));
        }
        self.follow(daemon, followed).await;
    }

    /// `followed` in each ready worktree followed to its code now; one that
    /// cannot be followed stays where it was, and the others go on.
    pub async fn follow(&self, daemon: &dyn Daemon, followed: Vec<&mut dyn Followed>) {
        let mut by_space: BTreeMap<SpaceId, Vec<&mut dyn Followed>> = BTreeMap::new();
        for code in followed {
            by_space.entry(code.space().clone()).or_default().push(code);
        }
        for (space, references) in by_space {
            if let Err(error) = self.follow_in(daemon, &space, references).await {
                crate::log!("code in {space} not followed: {error:#}");
            }
        }
    }

    /// Follow `references` into the worktree of the space `space`, while it
    /// is a ready workspace, keeping the versions they reach.
    async fn follow_in(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        mut references: Vec<&mut dyn Followed>,
    ) -> Result<()> {
        let Some(workspace) = daemon
            .spaces()
            .find_space(space)
            .await?
            .and_then(|space| space.into_workspace().ok())
        else {
            return Ok(());
        };
        if workspace.state != WorkspaceState::Ready {
            return Ok(());
        }
        let steps = steps(&workspace.path, &references).await?;
        if self.record_steps(&mut references, steps).await? {
            self.keep_versions_of_workspace(daemon, &workspace).await;
        }
        Ok(())
    }

    /// Move each of `references` that `steps` names by its index to where
    /// its step took it, unless another read moved it meanwhile, in one
    /// write; whether any moved.
    async fn record_steps(
        &self,
        references: &mut [&mut dyn Followed],
        steps: Vec<(usize, Step)>,
    ) -> Result<bool> {
        let moves: Vec<Move> = (steps.iter())
            .map(|(index, step)| Move {
                row: references[*index].row(),
                from: references[*index].latest().clone(),
                latest: step.latest.clone(),
                state: step.state,
            })
            .collect();
        let recorded = (self.store)
            .write(move |tx| record_moves(tx, &moves))
            .await?;
        let mut moved = false;
        for ((index, step), recorded) in steps.into_iter().zip(recorded) {
            if recorded {
                references[index].moved(step.latest, step.state);
                moved = true;
            }
        }
        Ok(moved)
    }

    /// Keep the versions the references in `workspace`'s worktree reach.
    async fn keep_versions_of_workspace(&self, daemon: &dyn Daemon, workspace: &Workspace) {
        let repository = workspace.repository_id();
        (self.keep_code_versions(daemon, repository, [workspace.id.clone()])).await;
    }
}

/// The version of each file of `references` in the worktree `root` that
/// is still there, by path, read in one Git call.
async fn current_versions(
    root: &Path,
    references: &[&mut dyn Followed],
) -> Result<HashMap<String, String>> {
    let mut paths: Vec<&str> = (references.iter())
        .map(|code| code.latest())
        .filter(|latest| latest.blob.is_some() && root.join(&latest.path).is_file())
        .map(|latest| latest.path.as_str())
        .collect();
    paths.sort_unstable();
    paths.dedup();
    let blobs = git::code_versions::hash(root, &paths).await?;
    Ok(paths.into_iter().map(str::to_owned).zip(blobs).collect())
}

/// Where following takes something: its record, from where it was last
/// followed to where a step took it.
struct Move {
    row: Row,
    from: CodeAt,
    latest: CodeAt,
    state: CodeState,
}

/// Record each of `moves`, unless another read moved its code meanwhile;
/// whether each moved, in order.
fn record_moves(tx: &Write<'_>, moves: &[Move]) -> Result<Vec<bool>> {
    let mut recorded = vec![false; moves.len()];
    let (mut edits, mut at) = (Vec::new(), Vec::new());
    for (index, change) in moves.iter().enumerate() {
        match &change.row {
            Row::Reference(id) => {
                recorded[index] =
                    records::follow(tx, *id, &change.from, &change.latest, change.state)?;
            }
            Row::Edit { space, number } => {
                at.push(index);
                edits.push(EditStep {
                    space: space.clone(),
                    number: *number,
                    from: change.from.clone(),
                    latest: change.latest.clone(),
                    state: change.state,
                });
            }
        }
    }
    for (index, moved) in at
        .into_iter()
        .zip(crate::edits::records::follow(tx, &edits)?)
    {
        recorded[index] = moved;
    }
    Ok(recorded)
}

/// Where each of `references` went in the worktree `root`, by its index,
/// for each that moved. One that cannot be followed stays where it was,
/// and the others go on.
async fn steps(root: &Path, references: &[&mut dyn Followed]) -> Result<Vec<(usize, Step)>> {
    let current = current_versions(root, references).await?;
    let mut steps = Vec::new();
    for (index, code) in references.iter().enumerate() {
        let now = current.get(&code.latest().path).map(String::as_str);
        match step(root, &**code, now).await {
            Ok(Some(step)) => steps.push((index, step)),
            Ok(None) => {}
            Err(error) => crate::log!("{:?} not followed: {error:#}", code.row()),
        }
    }
    Ok(steps)
}

/// Where `code` went in the worktree `root`, whose file at its path is
/// version `now` while it is there; none while nothing changed.
async fn step(root: &Path, code: &dyn Followed, now: Option<&str>) -> Result<Option<Step>> {
    let Some(blob) = &code.latest().blob else {
        let gone = !root.join(&code.latest().path).exists();
        return Ok(gone.then(|| outdated(code)).flatten());
    };
    if now == Some(blob.as_str()) {
        return Ok(None);
    }
    // Code once gone stays outdated until its file is back at its path, so
    // no read searches for a rename again.
    if now.is_none() && code.state() == CodeState::Outdated {
        return Ok(None);
    }
    let path = match now {
        Some(_) => code.latest().path.clone(),
        None => match renamed(root, code, blob).await? {
            Some(path) => path,
            None => return Ok(outdated(code)),
        },
    };
    let file = root.join(&path);
    let read = shoal_core::fsutil::off_runtime::run(move || Ok(std::fs::read(file).ok()));
    let Some(text) = read.await?.and_then(kept_text) else {
        return Ok(outdated(code));
    };
    let before = git::code_versions::read(root, blob).await?;
    let (lines, state) = mapped(code.latest().lines, &before, &text);
    let blob = git::code_versions::write(root, text).await?;
    Ok(Some(Step {
        latest: CodeAt {
            path,
            lines,
            blob: Some(blob),
        },
        state: code.state().then(state),
    }))
}

/// Where `lines` of `before` are in `after`, and what became of them; a
/// whole file changed.
fn mapped(lines: Option<Lines>, before: &str, after: &str) -> (Option<Lines>, CodeState) {
    match lines {
        Some(lines) => {
            let followed = code::follow(before, after, lines);
            (Some(followed.lines), followed.state)
        }
        None => (None, CodeState::Changed),
    }
}

/// `code` where it was, outdated, unless it is already.
fn outdated(code: &dyn Followed) -> Option<Step> {
    (code.state() != CodeState::Outdated).then(|| Step {
        latest: code.latest().clone(),
        state: CodeState::Outdated,
    })
}

/// Where the file of `code`, last at version `blob`, went if it was
/// renamed whole since the commit the reference was made at.
async fn renamed(root: &Path, code: &dyn Followed, blob: &str) -> Result<Option<String>> {
    let Some(commit) = code.commit() else {
        return Ok(None);
    };
    git::code_versions::renamed(root, commit, &code.latest().path, blob).await
}
