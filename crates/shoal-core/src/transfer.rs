use crate::execution::recovery::LastSessionExt;
use crate::execution::recovery::RecordExt;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::transcripts::CarriedSessionFile;
use shoal_protocol::transcripts::SessionFile;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{BufRead, Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

pub use carried::{CarriedSpaceExt, Placed, carried_spaces};
pub use shoal_protocol::transfer::{
    Arrived, CarriedRecord, CarriedSpace, Carrying, Claim, Consent, DeferredMove, ExportedSpace,
    ImportedMove, ImportedPackage, MachineDestination, Manifest, MoveDestination, MoveFailure,
    MoveOrder, MovePhase, MoveRecord, MoveReport, MoveSettled, PackageImport, PackageSource,
    PackagedFile, PackagedSessionFile, PackagedSpace, RecordArrival, RemovedDelivery, Sessions,
    SpaceMoved, SshDestination, StoppedExecutions, held_copies, package_name,
};

mod carried;

use crate::{
    config::Effective,
    execution::recovery::{Copied, LastSession, Record, StoppedAgent},
    model::RemovedSpace,
};
use shoal_protocol::transcripts;
use shoal_protocol::transcripts::Environments;

/// Another version refuses the package, since the shapes it holds change freely
/// between versions.
pub(crate) const FORMAT: &str = "shoal workspace";
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn other_version(version: &str) -> String {
    match version.contains('.') {
        true => format!(
            "the export was written by Shoal {version}, and this is Shoal {VERSION}; \
             import it with Shoal {version}, or export it again with this one"
        ),
        false => format!(
            "the export was written by an earlier Shoal, and this is Shoal {VERSION}; \
             export it again with this one"
        ),
    }
}

/// A session file of the packaged space `space` at `source`, which goes to
/// `path` in its agent's session directory.
#[derive(Debug, Clone)]
pub struct SessionSource {
    pub space: SpaceId,
    pub agent: crate::agent::Agent,
    pub session: AgentSessionId,
    pub path: PathBuf,
    pub source: PathBuf,
}

/// Those of `sessions`, which the agents of `space` reported.
pub fn session_sources(
    settings: &Effective,
    environments: &Environments,
    (space, sessions): (&SpaceId, &Sessions),
) -> (Vec<SessionSource>, Vec<String>) {
    let environments = environments.each();
    let mut seen = BTreeSet::new();
    let mut sources = Vec::new();
    let mut warnings = Vec::new();
    for (agent, session) in sessions.reported() {
        if !seen.insert(session) {
            continue;
        }
        let Some(store) = transcripts::store(settings.integration(agent)) else {
            continue;
        };
        match transcripts::find(store, &environments, session.as_str()) {
            Ok(found) => sources.extend(found.into_iter().flat_map(|found| {
                let directory = found.directory;
                found
                    .files
                    .files
                    .into_iter()
                    .map(move |path| SessionSource {
                        space: space.clone(),
                        agent: agent.to_owned(),
                        session: session.clone(),
                        source: directory.join(&path),
                        path,
                    })
            })),
            Err(error) => warnings.push(format!(
                "cannot export the files of {agent} session {session}: {error:#}"
            )),
        }
    }
    (sources, warnings)
}

/// `files` are the contents of each packaged space's files, in the manifest's
/// order.
pub async fn export(
    mut manifest: Manifest,
    sessions: Vec<SessionSource>,
    files: Vec<File>,
    bundles: Vec<PathBuf>,
    path: PathBuf,
) -> Result<(Manifest, Vec<String>)> {
    let (sessions, warnings) = tokio::task::spawn_blocking(move || open_sessions(sessions))
        .await
        .context("read the session files")?;
    manifest.session_files = sessions.iter().map(|(file, _)| file.clone()).collect();
    let written = manifest.clone();
    tokio::task::spawn_blocking(move || write_new(&path, &written, (&sessions, &files), &bundles))
        .await
        .context("write the export")??;
    Ok((manifest, warnings))
}

/// The order the package's bundles follow in.
pub fn packaged_mut(manifest: &mut Manifest) -> impl Iterator<Item = &mut PackagedSpace> {
    let carried = manifest
        .carried
        .iter_mut()
        .map(|carried| &mut carried.space);
    std::iter::once(&mut manifest.space).chain(carried)
}

/// The agent has stopped, so the file no longer grows.
type OpenedSessionFile = (PackagedSessionFile, File);

/// A session with a file that cannot be opened starts over, rather than the
/// export failing after its workspace's removal.
fn open_sessions(sessions: Vec<SessionSource>) -> (Vec<OpenedSessionFile>, Vec<String>) {
    let mut opened: Vec<OpenedSessionFile> = Vec::new();
    let mut failed: BTreeSet<(SpaceId, AgentSessionId)> = BTreeSet::new();
    let mut warnings = Vec::new();
    for source in sessions {
        let key = (source.space.clone(), source.session.clone());
        if failed.contains(&key) {
            continue;
        }
        match open_session_file(&source) {
            Ok(file) => opened.push((
                PackagedSessionFile {
                    space: source.space,
                    file: SessionFile {
                        agent: source.agent,
                        session: source.session,
                        path: source.path,
                        size: file.1,
                    },
                },
                file.0,
            )),
            Err(error) => {
                opened.retain(|(file, _)| (&file.space, &file.file.session) != (&key.0, &key.1));
                warnings.push(format!(
                    "left out the files of {} session {}: {error:#}",
                    source.agent, source.session
                ));
                failed.insert(key);
            }
        }
    }
    (opened, warnings)
}

fn open_session_file(source: &SessionSource) -> Result<(File, u64)> {
    let file =
        File::open(&source.source).with_context(|| format!("read {}", source.source.display()))?;
    let size = file.metadata()?.len();
    Ok((file, size))
}

pub trait ManifestExt: Sized {
    fn of(remote_url: Option<String>, removed: RemovedSpace) -> Self;

    fn name(&self) -> &SpaceName;

    fn sessions_on(&self, machine: Option<&str>, keep_sessions: Option<bool>) -> Sessions;

    fn carried_sessions_on(
        &self,
        carried: &CarriedSpace,
        machine: Option<&str>,
        keep_sessions: Option<bool>,
    ) -> Sessions;

    fn each_space_sessions(&self) -> impl Iterator<Item = Sessions>;

    fn packaged(&self) -> impl Iterator<Item = &PackagedSpace>;

    fn checkpoints(&self) -> BTreeMap<SpaceId, CheckpointNumber>;

    fn carries(&self, space: &SpaceId, session: &AgentSessionId) -> bool;
}

impl ManifestExt for Manifest {
    fn of(remote_url: Option<String>, removed: RemovedSpace) -> Self {
        let sessions = recorded_sessions(crate::process::machine::id(), &removed);
        Self {
            remote_url,
            space: PackagedSpace::of(removed),
            sessions: Some(sessions),
            session_files: Vec::new(),
            copy: None,
            carried: Vec::new(),
        }
    }

    fn name(&self) -> &SpaceName {
        &self.space.record.name
    }

    fn sessions_on(&self, machine: Option<&str>, keep_sessions: Option<bool>) -> Sessions {
        let Some(sessions) = &self.sessions else {
            return recorded_sessions(None, &self.space.record);
        };
        let space = &self.space.record.space_id;
        continued_on(self, (space, sessions), machine, keep_sessions)
    }

    fn carried_sessions_on(
        &self,
        carried: &CarriedSpace,
        machine: Option<&str>,
        keep_sessions: Option<bool>,
    ) -> Sessions {
        let space = &carried.space.record.space_id;
        continued_on(self, (space, &carried.sessions), machine, keep_sessions)
    }

    fn each_space_sessions(&self) -> impl Iterator<Item = Sessions> {
        let own = self.sessions.clone().unwrap_or_default();
        let carried = self.carried.iter().map(|carried| carried.sessions.clone());
        std::iter::once(own).chain(carried)
    }

    fn packaged(&self) -> impl Iterator<Item = &PackagedSpace> {
        let carried = self.carried.iter().map(|carried| &carried.space);
        std::iter::once(&self.space).chain(carried)
    }

    fn checkpoints(&self) -> BTreeMap<SpaceId, CheckpointNumber> {
        (self.packaged())
            .filter_map(|packaged| {
                let kept = packaged.record.worktree.as_deref()?;
                Some((packaged.record.space_id.clone(), kept.checkpoint.number))
            })
            .collect()
    }

    fn carries(&self, space: &SpaceId, session: &AgentSessionId) -> bool {
        (self.session_files.iter())
            .any(|packaged| &packaged.space == space && &packaged.file.session == session)
    }
}

pub trait PackagedSpaceExt: Sized {
    fn of(removed: RemovedSpace) -> Self;

    fn record_with(&self, sessions: Sessions) -> RemovedSpace;
}

impl PackagedSpaceExt for PackagedSpace {
    fn of(removed: RemovedSpace) -> Self {
        Self {
            notice_sequence: Default::default(),
            prerequisite: None,
            bundle: None,
            record: moved(removed),
            watches: None,
            files: Vec::new(),
            threads: Vec::new(),
            heard: Default::default(),
        }
    }

    fn record_with(&self, sessions: Sessions) -> RemovedSpace {
        with_sessions(&self.record, sessions)
    }
}

fn with_sessions(record: &RemovedSpace, sessions: Sessions) -> RemovedSpace {
    RemovedSpace {
        agents: sessions.agents,
        last_sessions: sessions.last_sessions,
        ..record.clone()
    }
}

fn recorded_sessions(machine: Option<String>, removed: &RemovedSpace) -> Sessions {
    Sessions {
        machine,
        agents: removed.agents.clone(),
        last_sessions: removed.last_sessions.clone(),
    }
}

fn write_new(
    path: &Path,
    manifest: &Manifest,
    (sessions, files): (&[OpenedSessionFile], &[File]),
    bundles: &[PathBuf],
) -> Result<()> {
    let directory = directory(path);
    let file = tempfile::NamedTempFile::new_in(directory)
        .with_context(|| format!("create a file in {}", directory.display()))?;
    let mut out = std::io::BufWriter::new(file.as_file());
    writeln!(out, "{FORMAT} {VERSION}")?;
    serde_json::to_writer(&mut out, manifest)?;
    writeln!(out)?;
    for (packaged, input) in sessions {
        write_part(&mut out, input, packaged.file.size, &packaged.file.path)?;
    }
    let attached: Vec<&PackagedFile> = (manifest.packaged())
        .flat_map(|packaged| &packaged.files)
        .collect();
    ensure!(
        attached.len() == files.len(),
        "the export lists {} attached files and holds {}",
        attached.len(),
        files.len()
    );
    for (file, input) in attached.into_iter().zip(files) {
        write_part(&mut out, input, file.bytes, &file.place)?;
    }
    for bundle in bundles {
        std::io::copy(&mut File::open(bundle)?, &mut out)?;
    }
    out.into_inner().map_err(|error| error.into_error())?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)
        .with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

fn write_part(out: &mut impl Write, input: &File, size: u64, path: &Path) -> Result<()> {
    let copied = std::io::copy(&mut input.take(size), out)?;
    ensure!(
        copied == size,
        "{} shrank while it was exported",
        path.display()
    );
    Ok(())
}

pub fn directory(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

pub fn read_manifest(input: &mut impl BufRead) -> Result<Manifest> {
    let mut header = String::new();
    input.read_line(&mut header)?;
    let version = header
        .trim_end()
        .strip_prefix(FORMAT)
        .and_then(|version| version.strip_prefix(' '))
        .context("not a Shoal export")?;
    ensure!(version == VERSION, "{}", other_version(version));
    let mut line = String::new();
    input.read_line(&mut line)?;
    serde_json::from_str(&line).context("read the export's manifest")
}

pub struct Parts {
    pub sessions: Vec<ImportedSessionFile>,
    pub files: BTreeMap<SpaceId, Vec<ImportedFile>>,
    pub bundles: BTreeMap<SpaceId, tempfile::NamedTempFile>,
}

pub struct ImportedSessionFile {
    pub space: SpaceId,
    pub file: SessionFile,
    pub contents: tempfile::NamedTempFile,
}

pub struct ImportedFile {
    pub file: PackagedFile,
    pub contents: tempfile::NamedTempFile,
}

/// An attached file a package carries, with its contents at `contents`.
#[derive(Debug, Clone)]
pub struct CarriedFile {
    pub file: PackagedFile,
    pub contents: PathBuf,
}

impl ImportedFile {
    pub fn carried(&self) -> CarriedFile {
        CarriedFile {
            file: self.file.clone(),
            contents: self.contents.path().to_owned(),
        }
    }

    fn read(input: &mut impl BufRead, file: PackagedFile, directory: &Path) -> Result<Self> {
        ensure!(
            file.stays_in_its_space(),
            "the export names the attached file {}, outside its space's files",
            file.place.display()
        );
        let contents = read_part(input, file.bytes, "an attached file", directory)?;
        Ok(Self { file, contents })
    }
}

impl ImportedSessionFile {
    pub fn carried(&self) -> CarriedSessionFile {
        CarriedSessionFile {
            file: self.file.clone(),
            contents: self.contents.path().to_owned(),
        }
    }
}

impl Parts {
    pub fn read(input: &mut impl BufRead, manifest: &Manifest, directory: &Path) -> Result<Self> {
        let sessions = manifest
            .session_files
            .iter()
            .map(|file| ImportedSessionFile::read(input, file.clone(), directory))
            .collect::<Result<_>>()?;
        let mut files = BTreeMap::new();
        for packaged in manifest.packaged() {
            let read = (packaged.files.iter())
                .map(|file| ImportedFile::read(input, file.clone(), directory))
                .collect::<Result<_>>()?;
            files.insert(packaged.record.space_id.clone(), read);
        }
        let mut bundles = BTreeMap::new();
        for packaged in manifest.packaged() {
            if let Some(size) = packaged.bundle {
                let bundle = read_part(input, size, "a bundle", directory)?;
                bundles.insert(packaged.record.space_id.clone(), bundle);
            }
        }
        let mut rest = [0; 1];
        ensure!(
            input.read(&mut rest)? == 0,
            "the export has data after its last part"
        );
        Ok(Self {
            sessions,
            files,
            bundles,
        })
    }
}

impl ImportedSessionFile {
    fn read(
        input: &mut impl BufRead,
        PackagedSessionFile { space, file }: PackagedSessionFile,
        directory: &Path,
    ) -> Result<Self> {
        ensure!(
            file.stays_in_session_directory(),
            "the export names the session file {}, outside the agent's session directory",
            file.path.display()
        );
        let contents = read_part(input, file.size, "a session file", directory)?;
        Ok(Self {
            space,
            file,
            contents,
        })
    }
}

fn read_part(
    input: &mut impl BufRead,
    size: u64,
    part: &str,
    directory: &Path,
) -> Result<tempfile::NamedTempFile> {
    let mut contents = tempfile::NamedTempFile::new_in(directory)?;
    let copied = std::io::copy(&mut input.take(size), &mut contents)?;
    ensure!(copied == size, "the export ends inside {part}");
    contents.flush()?;
    Ok(contents)
}

/// `sessions`, those of the packaged space `space`, as they continue on
/// `machine`.
fn continued_on(
    manifest: &Manifest,
    (space, sessions): (&SpaceId, &Sessions),
    machine: Option<&str>,
    keep_sessions: Option<bool>,
) -> Sessions {
    let sessions = kept_on(manifest, (space, sessions), machine, keep_sessions);
    match manifest.copy {
        Some(copied) => copied_sessions(sessions, copied),
        None => sessions,
    }
}

fn kept_on(
    manifest: &Manifest,
    (space, sessions): (&SpaceId, &Sessions),
    machine: Option<&str>,
    keep_sessions: Option<bool>,
) -> Sessions {
    let exporting = machine.is_some() && sessions.machine.as_deref() == machine;
    let keeps = |session: &Option<AgentSessionId>| {
        session.as_ref().is_some_and(|session| {
            keep_sessions.unwrap_or_else(|| exporting || manifest.carries(space, session))
        })
    };
    let agents = sessions.agents.iter().cloned().map(|agent| {
        if !keeps(&agent.record.session) {
            moved_agent(agent)
        } else if exporting {
            agent
        } else {
            StoppedAgent {
                record: agent.record.elsewhere(),
                ..agent
            }
        }
    });
    let last_sessions = sessions.last_sessions.iter().cloned().map(|last| {
        if !keeps(&last.session) {
            last.moved()
        } else if exporting {
            last
        } else {
            LastSession {
                origin: None,
                ..last
            }
        }
    });
    Sessions {
        machine: sessions.machine.clone(),
        agents: agents.collect(),
        last_sessions: last_sessions.collect(),
    }
}

fn moved(removed: RemovedSpace) -> RemovedSpace {
    RemovedSpace {
        agents: removed.agents.into_iter().map(moved_agent).collect(),
        last_sessions: removed
            .last_sessions
            .into_iter()
            .map(LastSession::moved)
            .collect(),
        session_files: Vec::new(),
        ..removed
    }
}

/// A copy's agents run as executions of their own, since the original's may
/// still run and each import is another copy.
fn copied_sessions(sessions: Sessions, copied: Copied) -> Sessions {
    let execution = ExecutionId::generate;
    let agents = sessions.agents.into_iter().map(|agent| {
        let record = agent.record.elsewhere();
        StoppedAgent {
            execution: execution(),
            record: Record {
                copied: Some(copied),
                ..record
            },
            ..agent
        }
    });
    let last_sessions = sessions.last_sessions.into_iter().map(|last| LastSession {
        execution: execution(),
        copied: Some(copied),
        origin: None,
        ..last
    });
    Sessions {
        agents: agents.collect(),
        last_sessions: last_sessions.collect(),
        ..sessions
    }
}

fn moved_agent(agent: StoppedAgent) -> StoppedAgent {
    StoppedAgent {
        record: agent.record.moved(),
        ..agent
    }
}

#[cfg(test)]
mod tests;
