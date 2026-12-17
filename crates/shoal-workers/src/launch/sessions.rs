//! The agents' session files that `shoal restore --from` puts in place.
use shoal_protocol::transcripts::CarriedSessionFile;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    io::Read,
    path::{Path, PathBuf},
};

use anyhow::{Result, ensure};

use crate::{
    agent::Agent,
    caller::Caller,
    config::Effective,
    launch::environment,
    model::{RemovedSpace, Space},
    protocol::ConfigTarget,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::transcripts::{self, AgentEnvironment};

/// What an import does with a session file already where it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Existing {
    /// Replace it with one that continues it, as a session that went to
    /// another machine and came back does.
    Continued,
    /// Keep it, whatever the import holds, as a copy's import does: its
    /// session may still run here, writing to it.
    Kept,
}

impl Existing {
    /// What the import of a space does, a `copy` or not.
    pub fn of_copy(copy: bool) -> Self {
        match copy {
            true => Self::Kept,
            false => Self::Continued,
        }
    }
}

/// Put the session files an import carried where the agents of `space` look
/// for them, as [`place`] does with the files there as `existing` says. A
/// development build leaves them to the installed Shoal. Failures only
/// warn; that agent's resume then fails to find its session. Returns
/// whether every file is in place.
pub async fn install_session_files(
    caller: Caller<'_>,
    space: &Space,
    files: &[CarriedSessionFile],
    existing: Existing,
) -> bool {
    let paths = caller.paths;
    if files.is_empty() {
        return true;
    }
    let space_environment = environment::agent_environment(paths, space).await;
    let places = SessionPlaces {
        target: ConfigTarget::space(space),
        environment: &space_environment,
        acp_sessions: Some(paths.acp_sessions(&space.id)),
    };
    place_session_files(caller, places, files, existing).await
}

/// Where the agents of a space look for their sessions' files.
struct SessionPlaces<'a> {
    /// Whose settings describe the agents.
    target: ConfigTarget,
    /// The space's `[env]`.
    environment: &'a BTreeMap<String, OsString>,
    /// Where Shoal keeps the space's sessions served over ACP; none for
    /// a fork's files, which name no space.
    acp_sessions: Option<PathBuf>,
}

/// Put `files` where the agents look for them in `places`, as [`place`]
/// does with the files there as `existing` says. A development build
/// leaves them to the installed Shoal. Failures only warn; that agent's
/// start from the session then fails to find it. Returns whether every
/// file is in place.
async fn place_session_files(
    caller: Caller<'_>,
    places: SessionPlaces<'_>,
    files: &[CarriedSessionFile],
    existing: Existing,
) -> bool {
    let paths = caller.paths;
    if !shoal_core::build::changes_user_files() {
        return false;
    }
    let settings = match crate::settings::of(paths, places.target).await {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!("warning: cannot place the agents' session files: {error:#}");
            return false;
        }
    };
    let mut directories = BTreeMap::new();
    let mut placed_all = true;
    for imported in files {
        let agent = &imported.file.agent;
        let directory = directories.entry(agent.clone()).or_insert_with(|| {
            session_dir(
                &settings,
                (places.environment, places.acp_sessions.as_deref()),
                (&paths.home, caller.env),
                agent,
            )
        });
        let placed = match directory {
            Ok(Some(directory)) => place(directory, imported, existing),
            Ok(None) => Err(anyhow::anyhow!("{agent} keeps no session files")),
            Err(error) => Err(anyhow::anyhow!("{error:#}")),
        };
        if let Err(error) = placed {
            placed_all = false;
            eprintln!(
                "warning: cannot place {} of {agent} session {}: {error:#}",
                imported.file.path.display(),
                imported.file.session
            );
        }
    }
    placed_all
}

/// `shoal internal place-sessions`: put the session files that stdin lists,
/// with where each one's contents are, where the agents look for them. The
/// settings of `repository`, else of the global config, say where. A file
/// already there stays when the carried one does not continue it. Exits 1
/// when a file could not be placed, so the fork that needs it is refused. A
/// development build leaves them to the installed Shoal.
pub async fn place_forked_sessions(
    caller: Caller<'_>,
    repository: Option<shoal_ids::repository_ids::RepositoryId>,
) -> Result<i32> {
    let files: Vec<CarriedSessionFile> = serde_json::from_reader(std::io::stdin().lock())?;
    if !shoal_core::build::changes_user_files() {
        eprintln!(
            "warning: a development build leaves the forked session's files to the installed Shoal"
        );
        return Ok(0);
    }
    let target = match repository {
        Some(repository) => ConfigTarget::Repository(repository.into()),
        None => ConfigTarget::Global,
    };
    let places = SessionPlaces {
        target,
        environment: &BTreeMap::new(),
        acp_sessions: None,
    };
    Ok(
        match place_session_files(caller, places, &files, Existing::Continued).await {
            true => 0,
            false => 1,
        },
    )
}

/// Put `files`, which the daemon kept with the removal record `restored`,
/// where the agents of `space`, which restores it, look for them. Once all
/// are in place, have the daemon delete them.
pub async fn install_kept_session_files(
    caller: Caller<'_>,
    space: &Space,
    restored: &RemovedSpace,
    files: &[CarriedSessionFile],
) {
    let paths = caller.paths;
    if files.is_empty() {
        return;
    }
    let selector = SpaceSelector::id(&space.id);
    let existing = Existing::of_copy(restored.is_copy());
    // Left behind, the space's next removal record lists them again.
    if !install_session_files(caller, space, files, existing).await {
        return;
    }
    if let Err(error) = crate::client::removal::drop_restored_sessions(paths, selector).await {
        eprintln!("warning: cannot delete the kept session files: {error:#}");
    }
}

/// Copy the files of `session`, which agent `name` under `settings` forks
/// from in `space`, to where its tool looks under the space's `[env]`. They
/// come from where the tool keeps them without it, as for a session another
/// machine carried here. A failure only warns; the fork then starts from
/// what that directory has.
pub async fn find_forked_session(
    caller: Caller<'_>,
    space: &crate::agents::HomeRecords,
    (settings, name): (&Effective, &Agent),
    session: &shoal_ids::agent_session_ids::AgentSessionId,
) {
    let paths = caller.paths;
    if !shoal_core::build::changes_user_files() {
        return;
    }
    let Some(store) = transcripts::store(settings.integration(name)) else {
        return;
    };
    let space_environment = match space {
        crate::agents::HomeRecords::Workspace(workspace) => {
            environment::agent_environment(paths, &Space::from(workspace.clone())).await
        }
        crate::agents::HomeRecords::Chat { chat, .. } => {
            environment::agent_environment(paths, &chat.clone()).await
        }
    };
    let home = &paths.home;
    let directories = (
        session_dir(
            settings,
            (&space_environment, None),
            (home, caller.env),
            name,
        ),
        session_dir(settings, (&BTreeMap::new(), None), (home, caller.env), name),
    );
    let (Ok(Some(directory)), Ok(Some(default))) = directories else {
        return;
    };
    if let Err(error) = copy_session(store, (&default, &directory), (name, session)) {
        eprintln!("warning: cannot find {name} session {session} where the fork looks: {error:#}");
    }
}

/// Copy the files of `session` of agent `name` that `store` keeps in
/// `default` into `directory`, unless they are there already. A copy there
/// that they continue is replaced, as after the session was carried again.
/// One that went its own way is kept.
fn copy_session(
    store: &dyn transcripts::Store,
    (default, directory): (&Path, &Path),
    (name, session): (&Agent, &shoal_ids::agent_session_ids::AgentSessionId),
) -> Result<()> {
    if default == directory {
        return Ok(());
    }
    for path in store.session_files(default, session.as_str())?.files {
        let file = transcripts::SessionFile {
            agent: name.clone(),
            session: session.clone(),
            size: 0,
            path,
        };
        let contents = default.join(&file.path);
        place(
            directory,
            &CarriedSessionFile { file, contents },
            Existing::Continued,
        )?;
    }
    Ok(())
}

/// The directory agent `name`, as `settings` describes it, keeps its
/// sessions' files in when it runs with its space's `[env]`,
/// `space_environment`, under `home`, from a process that inherited
/// `inherited`. An agent served over ACP keeps them in `acp_sessions`.
fn session_dir(
    settings: &Effective,
    (space_environment, acp_sessions): (&BTreeMap<String, OsString>, Option<&Path>),
    (home, inherited): (&Path, &crate::env::Environment),
    name: &Agent,
) -> Result<Option<PathBuf>> {
    let mut configured = space_environment.clone();
    settings
        .launch(name)
        .environment
        .layer(&mut configured, home);
    let environment = AgentEnvironment {
        acp_sessions,
        ..AgentEnvironment::new(home, &configured, inherited)
    };
    transcripts::store(settings.integration(name))
        .map(|store| store.session_dir(&environment))
        .transpose()
}

/// Copy `imported` into the session directory `directory`. A file already
/// there stays unless `existing` lets the imported one replace it and it
/// continues the file, as a session that went to another machine and came
/// back does; one that differs otherwise is a conflict, which keeps it and
/// warns.
fn place(directory: &Path, imported: &CarriedSessionFile, existing: Existing) -> Result<()> {
    let destination = directory.join(&imported.file.path);
    let replaces = destination.exists();
    if replaces && existing == Existing::Kept {
        return Ok(());
    }
    if replaces {
        ensure!(
            continues(&destination, &imported.contents)?,
            "{} differs from the session's file here, which stays",
            destination.display()
        );
    }
    let parent = destination.parent().unwrap_or(directory);
    std::fs::create_dir_all(parent)?;
    let partial = tempfile::NamedTempFile::new_in(parent)?;
    std::fs::copy(&imported.contents, partial.path())?;
    match replaces {
        true => partial.persist(&destination)?,
        false => partial.persist_noclobber(&destination)?,
    };
    Ok(())
}

/// Whether the file `imported` starts with all of `existing`, as a
/// transcript does once its session went on.
fn continues(existing: &Path, imported: &Path) -> std::io::Result<bool> {
    let existing_size = std::fs::metadata(existing)?.len();
    if existing_size > std::fs::metadata(imported)?.len() {
        return Ok(false);
    }
    let mut existing = std::io::BufReader::new(std::fs::File::open(existing)?);
    let mut imported = std::io::BufReader::new(std::fs::File::open(imported)?);
    let mut left = [0; 8192];
    let mut right = [0; 8192];
    loop {
        let read = existing.read(&mut left)?;
        if read == 0 {
            return Ok(true);
        }
        imported.read_exact(&mut right[..read])?;
        if left[..read] != right[..read] {
            return Ok(false);
        }
    }
}

#[cfg(test)]
mod tests;
