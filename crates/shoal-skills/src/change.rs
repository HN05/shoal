//! `shoal skill add` and `rm`: changing a skill source itself, the one
//! source of truth, so the change reaches every machine that reads it, as
//! `docs/design/modes.md` describes. A change is planned, which reads and
//! writes nothing of the source, then applied once its caller may.
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use shoal_core::config::sources::{EnabledSource, Location};
use shoal_protocol::skills::{
    Replacing, SkillChange, SkillChangeKind, SkillChangeOutcome, SkillChanged, SkillEdit,
};

use shoal_daemon_base::log;
use shoal_git::source_clone;
use shoal_refs::CommitId;

use crate::{Skills, directory, reach, record::Record, skill::File};

mod choose;
mod frontmatter;
mod input;
mod write;

use choose::Choice;

/// What planning a change came to.
pub enum Planning {
    /// What the caller answers before the change, or a change that needs
    /// no write.
    Answer(SkillChangeOutcome),
    Write(Box<Planned>),
}

/// A change to make to a source, which [`Skills::apply_change`] makes once
/// its caller may.
#[must_use]
pub struct Planned {
    source: EnabledSource,
    name: String,
    /// The skill's files to write, or `None` to remove it.
    files: Option<Files>,
    /// What the source held under the skill's name when planned, which the
    /// diff shows the change from.
    held: Option<Files>,
    change: SkillChangeKind,
    diff: String,
    /// The local skill the added folder is, which Shoal manages once the
    /// source supplies it.
    adopt: Adoption,
}

impl Planned {
    /// The change as an approval binds it: its source, skill and kind, and
    /// a digest of the files it writes, which [`Self::diff`] shows.
    pub fn action(&self) -> String {
        let (verb, preposition) = match self.change {
            SkillChangeKind::Removed => ("remove", "from"),
            SkillChangeKind::Updated => ("replace", "in"),
            SkillChangeKind::Added => ("add", "to"),
            SkillChangeKind::Unchanged => ("manage the local copy of", "from"),
        };
        let digest = (self.files.as_ref())
            .map(|files| format!(" (sha256 {})", digest(files)))
            .unwrap_or_default();
        format!(
            "{verb} skill {} {preposition} source {}{digest}",
            self.name, self.source.name
        )
    }

    pub fn diff(&self) -> &str {
        &self.diff
    }
}

/// A digest of `files`, their paths, modes and contents, which another set
/// of files does not share.
fn digest(files: &Files) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for (path, file) in files {
        hasher.update((path.len() as u64).to_le_bytes());
        hasher.update(path.as_bytes());
        hasher.update([u8::from(file.executable)]);
        hasher.update((file.contents.len() as u64).to_le_bytes());
        hasher.update(&file.contents);
    }
    hex::encode(&hasher.finalize()[..8])
}

/// Whether `replacing` lets a change replace a skill with the diff whose
/// digest is `diff`.
fn replaces(replacing: &Replacing, diff: &str) -> bool {
    match replacing {
        Replacing::Ask => false,
        Replacing::Any => true,
        Replacing::Accepted { diff: accepted } => accepted == diff,
    }
}

/// A digest of `text`, such as a diff a caller accepts.
fn text_digest(text: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(&Sha256::digest(text.as_bytes())[..8])
}

/// The added folder as a local skill in the tools' skill directories.
#[derive(Default)]
struct Adoption {
    /// The real skill directories that hold it.
    directories: Vec<PathBuf>,
    /// Its files when planned, which a folder edited since no longer holds.
    files: Files,
}

/// A skill's files by their paths in its folder.
type Files = std::collections::BTreeMap<String, File>;

/// What a change acts on, and the sources that could take it.
struct Subject {
    name: String,
    /// The files it adds; `None` for a removal.
    files: Option<Files>,
    /// The files it adds as read, before Shoal wrote their frontmatter.
    read: Option<Files>,
    candidates: Vec<String>,
    /// What the candidates are, which a refusal names.
    what: String,
}

/// The files of the skill folder at `folder`, or `None` without its
/// `SKILL.md`.
fn read_held(folder: &Path) -> Result<Option<Files>> {
    if !folder.join(crate::skill::SKILL_FILE).is_file() {
        return Ok(None);
    }
    Ok(Some(crate::read::files(folder)?))
}

/// A new directory in `edits` that holds each of `sides`, a folder by its
/// path there with its files; an empty folder for a side without files.
fn sides_in_scratch(
    edits: &Path,
    sides: [(String, Option<Files>); 2],
) -> Result<tempfile::TempDir> {
    std::fs::create_dir_all(edits).with_context(|| format!("create {}", edits.display()))?;
    let scratch = (tempfile::Builder::new().prefix(".diff-").tempdir_in(edits))
        .with_context(|| format!("create a directory in {}", edits.display()))?;
    for (side, files) in sides {
        let folder = scratch.path().join(side);
        write::change_folder(&folder, None, files.as_ref())?;
        std::fs::create_dir_all(&folder).with_context(|| format!("create {}", folder.display()))?;
    }
    Ok(scratch)
}

/// Those of `directories`, the tools' skill directories, whose entry `name`
/// is the folder at `path` and holds a local skill, by their real paths.
fn local_skill_directories(
    path: &Path,
    name: &str,
    directories: Vec<PathBuf>,
) -> Result<Vec<PathBuf>> {
    if !path.is_dir() || path.file_name().and_then(|file| file.to_str()) != Some(name) {
        return Ok(Vec::new());
    }
    let Some(parent) = path.parent() else {
        return Ok(Vec::new());
    };
    let parent = reach::resolved(parent)?;
    let mut local = Vec::new();
    for directory in directories {
        let real = reach::resolved(&directory)?;
        let managed = Record::load(&real)?.is_some_and(|record| record.managed.contains(name));
        if real == parent && !managed && !local.contains(&real) {
            local.push(real);
        }
    }
    Ok(local)
}

/// Refuse to add a skill that `source`'s `skills` list leaves out, which no
/// machine would install.
fn ensure_listed(source: &EnabledSource, subject: &Subject) -> Result<()> {
    let only = source.skills.as_ref().and_then(|kind| kind.only.as_ref());
    let left_out = only.is_some_and(|only| !only.contains(&subject.name));
    ensure!(
        subject.files.is_none() || !left_out,
        "source {source}'s skills list leaves out {name}, so no machine would install it; add it to [machine.sources.{source}.skills] skills first",
        source = source.name,
        name = subject.name,
    );
    Ok(())
}

/// The source of `sources` named `name`.
fn named(sources: &[EnabledSource], name: &str) -> Result<EnabledSource> {
    (sources.iter())
        .find(|source| source.name == name)
        .cloned()
        .with_context(|| format!("source {name} is gone"))
}

/// Refuse to add the skill `name` to `source` while `supplying`, other
/// sources, supply one of that name: the clash would install neither on
/// any machine.
fn ensure_unclaimed(source: &str, name: &str, supplying: &[String]) -> Result<()> {
    ensure!(
        supplying.is_empty(),
        "source {} supplies a skill named {name} already, and two sources of one name install neither; change it there with --source, or leave it out of that source's skills list before adding it to {source}",
        supplying.join(", ")
    );
    Ok(())
}

/// What `subject` does to the source `source`, which holds `held` under
/// its name.
fn change_kind(source: &str, subject: &Subject, held: Option<&Files>) -> Result<SkillChangeKind> {
    Ok(match (&subject.files, held) {
        (Some(files), Some(held)) if files == held => SkillChangeKind::Unchanged,
        (Some(_), Some(_)) => SkillChangeKind::Updated,
        (Some(_), None) => SkillChangeKind::Added,
        (None, Some(_)) => SkillChangeKind::Removed,
        (None, None) => bail!("source {source} has no skill {}", subject.name),
    })
}

impl Skills {
    /// Plan `change`: choose its source, read the skill it adds and the
    /// source's own after fetching it, and say what the caller must answer
    /// first, such as a diff that replaces a skill.
    pub async fn plan_change(&self, change: SkillChange) -> Result<Planning> {
        ensure!(
            self.reach.writes(),
            "a development build leaves skill sources to the installed Shoal"
        );
        let sources = self.skill_sources()?;
        let subject = self.subject(&change.edit, &sources).await?;
        let source = match self.choose_source(&change, &subject)? {
            Choice::Ask(sources) => {
                return Ok(Planning::Answer(SkillChangeOutcome::ChooseSource {
                    sources,
                }));
            }
            Choice::Source(name) => named(&sources, &name)?,
        };
        self.refresh(&source).await?;
        ensure_listed(&source, &subject)?;
        (self.ensure_no_other_supplies(&sources, &source, &subject.name, subject.files.is_some()))
            .await?;
        let held = self.held(&source, &subject.name).await?;
        let kind = change_kind(&source.name, &subject, held.as_ref())?;
        let adopt = self.adoptable(&change.edit, &subject).await?;
        let answer = |answer| Ok(Planning::Answer(answer));
        // A local copy of what the source holds still needs adopting.
        if kind == SkillChangeKind::Unchanged && adopt.directories.is_empty() {
            return answer(SkillChangeOutcome::Changed(SkillChanged {
                source: source.name,
                name: subject.name,
                change: kind,
                commit: None,
                adopted: Vec::new(),
            }));
        }
        let diff = (self.diff(&subject.name, held.as_ref(), subject.files.as_ref())).await?;
        let accept = text_digest(&diff);
        if kind == SkillChangeKind::Updated && !replaces(&change.replace, &accept) {
            return answer(SkillChangeOutcome::ConfirmReplace {
                source: source.name,
                name: subject.name,
                diff,
                accept,
            });
        }
        Ok(Planning::Write(Box::new(Planned {
            source,
            name: subject.name,
            files: subject.files,
            held,
            change: kind,
            diff,
            adopt,
        })))
    }

    /// The enabled sources that supply skills.
    fn skill_sources(&self) -> Result<Vec<EnabledSource>> {
        let sources = (self.enabled_sources())
            .context("the config's sources do not check; `shoal config validate` says why")?;
        Ok((sources.into_iter())
            .filter(|source| source.skills.is_some())
            .collect())
    }

    /// What `edit` acts on, of `sources`: the skill it reads to add, which
    /// any of them could take, or the name it removes from those that hold
    /// it.
    async fn subject(&self, edit: &SkillEdit, sources: &[EnabledSource]) -> Result<Subject> {
        match edit {
            SkillEdit::Add {
                path,
                name,
                description,
            } => {
                let (path, name, description) = (path.clone(), name.clone(), description.clone());
                let read = tokio::task::spawn_blocking(move || {
                    input::read(&path, name.as_deref(), description.as_deref())
                });
                let (skill, read) = read.await??;
                Ok(Subject {
                    name: skill.name,
                    files: Some(skill.files),
                    read: Some(read),
                    candidates: sources.iter().map(|source| source.name.clone()).collect(),
                    what: "sources with a skills table".to_owned(),
                })
            }
            SkillEdit::Remove { name } => {
                shoal_protocol::validate::name("skill", name)?;
                self.refresh_all(sources).await;
                Ok(Subject {
                    name: name.clone(),
                    files: None,
                    read: None,
                    candidates: self.sources_holding(sources, name).await?,
                    what: format!("sources that supply the skill {name}"),
                })
            }
        }
    }

    /// Make the change `planned` describes, then install on this machine
    /// at once; every other machine installs at its next fetch.
    pub async fn apply_change(&self, planned: Planned) -> Result<SkillChanged> {
        let _edit = self.edits.lock().await;
        let base = self.ensure_still_held(&planned).await?;
        let commit = self.write_change(&planned, base.as_ref()).await?;
        let adopted = self.adopt_once_supplied(&planned).await?;
        self.install_everywhere().await;
        Ok(SkillChanged {
            source: planned.source.name,
            name: planned.name,
            change: planned.change,
            commit: commit.map(|commit| commit.to_string()),
            adopted,
        })
    }

    /// Record the local skill `name` as managed in each directory of
    /// `adoption` that still holds the files it was planned with; those it
    /// was recorded in.
    async fn adopt(&self, adoption: &Adoption, name: &str) -> Result<Vec<PathBuf>> {
        let _pass = self.passes.lock().await;
        let (directories, name) = (adoption.directories.clone(), name.to_owned());
        let files = adoption.files.clone();
        tokio::task::spawn_blocking(move || {
            let mut adopted = Vec::new();
            for directory in directories {
                // A copy edited since it was planned stays local, rather than
                // give way to the source's older one.
                if crate::read::files(&directory.join(&name))? == files {
                    directory::adopt(&directory, &name)?;
                    adopted.push(directory);
                }
            }
            Ok(adopted)
        })
        .await?
    }

    /// The source `change` names, the only one of `subject`'s candidates,
    /// or the default; else the candidates for the caller to choose from.
    fn choose_source(&self, change: &SkillChange, subject: &Subject) -> Result<Choice> {
        let default = self.config.current().machine.skills.default_source.clone();
        choose::choose(
            subject.candidates.clone(),
            change.source.as_deref(),
            default.as_deref(),
            &subject.what,
        )
    }

    /// The local skill that `edit` adds as `subject`, which Shoal manages
    /// once the source supplies it.
    async fn adoptable(&self, edit: &SkillEdit, subject: &Subject) -> Result<Adoption> {
        let (SkillEdit::Add { path, .. }, Some(read)) = (edit, &subject.read) else {
            return Ok(Adoption::default());
        };
        let directories = self.local_skill_directories(path, &subject.name).await?;
        // The files as the skill was read: a folder edited since then is
        // another one, which adoption leaves local.
        let files = read.clone();
        Ok(Adoption { directories, files })
    }

    /// Write `planned` to its source; the commit pushed to a Git source.
    /// Write `planned` to its source; the commit pushed to a Git source,
    /// whose edit starts from `base`, the clone's commit it was checked at.
    async fn write_change(
        &self,
        planned: &Planned,
        base: Option<&CommitId>,
    ) -> Result<Option<CommitId>> {
        let kind = (planned.source.skills.as_ref()).context("the source supplies no skills")?;
        let relative = kind.path.join(&planned.name);
        match &planned.source.location {
            _ if planned.change == SkillChangeKind::Unchanged => Ok(None),
            Location::Git { .. } => {
                let base = base.context("a Git source's change is checked at a commit")?;
                self.push_change(planned, &relative, base).await
            }
            Location::Directory(root) => {
                self.write_in_place(planned, &root.join(&relative)).await?;
                Ok(None)
            }
        }
    }

    /// Fetch `planned`'s source, then adopt its local copies; the
    /// directories adopted in. A pass before the clone supplies the skill
    /// would retire an adopted copy as a managed skill no source has, so a
    /// failed fetch adopts nothing: the change landed, and the next
    /// scheduled fetch brings it.
    async fn adopt_once_supplied(&self, planned: &Planned) -> Result<Vec<PathBuf>> {
        match self.refresh(&planned.source).await {
            Ok(()) => self.adopt(&planned.adopt, &planned.name).await,
            Err(error) => {
                log!("skills: {error:#}");
                Ok(Vec::new())
            }
        }
    }

    /// Fetch each Git source of `sources`, so what another machine pushed
    /// since the last fetch counts. A source that cannot be fetched counts
    /// as its clone has it, logged, rather than stop a change to another.
    async fn refresh_all(&self, sources: &[EnabledSource]) {
        for source in sources {
            if let Err(error) = self.refresh(source).await {
                log!("skills: {error:#}");
            }
        }
    }

    /// Refuse to add the skill `name` to `source`, when `adding`, while
    /// another of `sources` supplies the name, as [`ensure_unclaimed`] says
    /// why.
    async fn ensure_no_other_supplies(
        &self,
        sources: &[EnabledSource],
        source: &EnabledSource,
        name: &str,
        adding: bool,
    ) -> Result<()> {
        if !adding {
            return Ok(());
        }
        let others: Vec<EnabledSource> = (sources.iter())
            .filter(|other| other.name != source.name)
            .cloned()
            .collect();
        self.refresh_all(&others).await;
        let supplying = self.sources_holding(&others, name).await?;
        ensure_unclaimed(&source.name, name, &supplying)
    }

    /// Refuse `planned` once its source no longer holds what the plan read,
    /// so another change made meanwhile is never replaced unasked, or once
    /// another source came to supply the name it adds.
    /// The commit of a Git source's clone that it was checked at.
    async fn ensure_still_held(&self, planned: &Planned) -> Result<Option<CommitId>> {
        self.refresh(&planned.source).await?;
        let (held, base) = self.held_at(&planned.source, &planned.name).await?;
        ensure!(
            held == planned.held,
            "source {} changed the skill {} since this change was planned; run the command again",
            planned.source.name,
            planned.name
        );
        let sources = self.skill_sources()?;
        let adding = planned.files.is_some() && planned.change != SkillChangeKind::Unchanged;
        (self.ensure_no_other_supplies(&sources, &planned.source, &planned.name, adding)).await?;
        Ok(base)
    }

    /// Write `planned` to `folder`, the skill's folder in a directory
    /// source.
    async fn write_in_place(&self, planned: &Planned, folder: &Path) -> Result<()> {
        ensure!(
            self.reach.allows(&reach::resolved(folder)?),
            "a development build writes no skill source outside its temporary home"
        );
        let (folder, files) = (folder.to_owned(), planned.files.clone());
        let held = planned.held.clone();
        let changed = move || write::change_folder(&folder, held.as_ref(), files.as_ref());
        tokio::task::spawn_blocking(changed).await?
    }

    /// Commit and push `planned` to its Git source, in an edit worktree.
    async fn push_change(
        &self,
        planned: &Planned,
        relative: &Path,
        base: &CommitId,
    ) -> Result<Option<CommitId>> {
        let message = match planned.change {
            SkillChangeKind::Removed => "Remove",
            SkillChangeKind::Updated => "Update",
            SkillChangeKind::Added | SkillChangeKind::Unchanged => "Add",
        };
        let message = format!("{message} skill {}", planned.name);
        let relative = relative.to_str().context("the skill's path is no UTF-8")?;
        let edits = self.edits_directory.clone();
        tokio::task::spawn_blocking(move || std::fs::create_dir_all(&edits))
            .await?
            .with_context(|| format!("create {}", self.edits_directory.display()))?;
        let commit = write::Commit {
            base,
            relative,
            held: planned.held.as_ref(),
            files: planned.files.as_ref(),
            message: &message,
        };
        let clone = self.clones.path(&planned.source.name);
        let worktree = self.edits_directory.join(&planned.source.name);
        write::push(&clone, &worktree, commit)
            .await
            .with_context(|| format!("change skill source {}", planned.source.name))
    }

    /// The names of `sources` that supply the skill `name` now: their files
    /// hold it and their `skills` list does not leave it out.
    async fn sources_holding(&self, sources: &[EnabledSource], name: &str) -> Result<Vec<String>> {
        let mut holding = Vec::new();
        for source in sources {
            let only = source.skills.as_ref().and_then(|kind| kind.only.as_ref());
            if only.is_some_and(|only| !only.contains(name)) {
                continue;
            }
            let held = self.held(source, name).await;
            let held = held.with_context(|| format!("read skill source {}", source.name))?;
            if held.is_some() {
                holding.push(source.name.clone());
            }
        }
        Ok(holding)
    }

    /// The files of the skill `name` in `source`'s files, read while no
    /// fetch changes them.
    async fn held(&self, source: &EnabledSource, name: &str) -> Result<Option<Files>> {
        let folder = self.skill_folder(source, name)?;
        let _pass = self.passes.lock().await;
        tokio::task::spawn_blocking(move || read_held(&folder)).await?
    }

    /// [`Self::held`], with the commit a Git source's clone has checked
    /// out, read together while no fetch changes them.
    async fn held_at(
        &self,
        source: &EnabledSource,
        name: &str,
    ) -> Result<(Option<Files>, Option<CommitId>)> {
        let folder = self.skill_folder(source, name)?;
        let _pass = self.passes.lock().await;
        let base = match &source.location {
            Location::Git { .. } => {
                Some(source_clone::head(&self.clones.path(&source.name)).await?)
            }
            Location::Directory(_) => None,
        };
        let held = tokio::task::spawn_blocking(move || read_held(&folder)).await??;
        Ok((held, base))
    }

    /// Where `source`'s files hold the skill `name`.
    fn skill_folder(&self, source: &EnabledSource, name: &str) -> Result<PathBuf> {
        let kind = (source.skills.as_ref()).context("the source supplies no skills")?;
        Ok(self.source_root(source).join(&kind.path).join(name))
    }

    /// Where `source`'s files are: a Git source's clone or a directory.
    fn source_root(&self, source: &EnabledSource) -> PathBuf {
        match &source.location {
            Location::Git { .. } => self.clones.path(&source.name),
            Location::Directory(path) => path.clone(),
        }
    }

    /// The diff from `held`, the files of the skill `name` a source holds,
    /// to `files`, those a change leaves there.
    async fn diff(
        &self,
        name: &str,
        held: Option<&Files>,
        files: Option<&Files>,
    ) -> Result<String> {
        let (old, new) = (format!("a/{name}"), format!("b/{name}"));
        let sides = [(old.clone(), held.cloned()), (new.clone(), files.cloned())];
        let edits = self.edits_directory.clone();
        let scratch = tokio::task::spawn_blocking(move || sides_in_scratch(&edits, sides));
        let scratch = scratch.await??;
        shoal_git::diff::between_directories(scratch.path(), &old, &new).await
    }

    /// The real skill directories of this machine's tools whose entry
    /// `name` is the folder at `path`, a local skill there.
    async fn local_skill_directories(&self, path: &Path, name: &str) -> Result<Vec<PathBuf>> {
        let directories: Vec<PathBuf> = (self.directories()?.into_values())
            .map(|directory| directory.path)
            .collect();
        let (path, name) = (path.to_owned(), name.to_owned());
        tokio::task::spawn_blocking(move || local_skill_directories(&path, &name, directories))
            .await?
    }
}

#[cfg(test)]
mod tests;
