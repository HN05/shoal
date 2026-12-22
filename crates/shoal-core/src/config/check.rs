use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use shoal_protocol::config::check::{ConfigCheck, ConfigFiles, FileCheck, FileLayer, Outcome};

use super::{
    Config, RexLayer, Shared, modes,
    repo::{self, ConfigLayers, RepoConfig},
};
use crate::{env::Environment, paths::Paths};

/// Check the global files and the repository layers `files` names through
/// the parses that loading and editing them run, changing nothing.
pub fn check(paths: &Paths, files: &ConfigFiles) -> ConfigCheck {
    let (shared, global) = global_files(paths);
    let worktree = (files.worktree.as_deref()).map(|directory| Checked {
        layer: FileLayer::WorktreeFile,
        path: repo::worktree_config_path(directory),
        read: Some(repo::load(directory)),
    });
    let repository = files
        .repository
        .as_deref()
        .map(repo::shared_config_path)
        .filter(|path| path.exists())
        .map(|path| Checked::read(FileLayer::SharedRepository, path, repo::parse));
    let local = (files.repository.as_deref()).map(|directory| Checked {
        layer: FileLayer::LocalConfig,
        path: repo::local_config_path(directory),
        read: Some(repo::load_local(directory)),
    });
    let combined = (worktree.is_some() || local.is_some()).then(|| {
        combine(
            paths,
            &global,
            worktree.as_ref(),
            repository.as_ref(),
            local.as_ref(),
        )
    });
    let files = [shared.report(), global.report()]
        .into_iter()
        .chain(worktree.as_ref().map(Checked::report))
        .chain(repository.as_ref().map(Checked::report))
        .chain(local.as_ref().map(Checked::report))
        .collect();
    ConfigCheck { files, combined }
}

/// The Lua files Shoal's Rex server loads under the global files as a
/// check reads them, changing nothing.
pub fn rex_layers(paths: &Paths, env: &Environment) -> Vec<RexLayer> {
    let (_, global) = global_files(paths);
    let inherit = global.valid().is_some_and(Config::inherits_rex_config);
    RexLayer::all(paths, inherit, env)
}

/// The shared file, and the global file over it.
fn global_files(paths: &Paths) -> (Checked<Shared>, Checked<Config>) {
    let shared = Checked::read(
        FileLayer::SharedConfig,
        Shared::path_for_check(paths),
        |text| Shared::parse(text, paths),
    );
    let global = shared.then(
        FileLayer::GlobalConfig,
        Config::path(paths),
        |text, shared| Config::parse_over(text, shared, paths),
    );
    (shared, global)
}

/// The repository files `file` stands for, where Shoal reads it: none for
/// the global files and Rex's Lua files, which every check covers, else the
/// worktree or the repository directory it lies in.
pub fn files_at(paths: &Paths, file: &Path) -> Result<ConfigFiles> {
    let file = canonical(file)?;
    let rex = RexLayer::all(paths, false, &Environment::default());
    let global = [Config::path(paths), Shared::path_for_check(paths)];
    if (global.iter().chain(rex.iter().map(|layer| &layer.path)))
        .any(|path| canonical(path).is_ok_and(|path| path == file))
    {
        return Ok(ConfigFiles::default());
    }
    let directory = file.parent().context("a config file has a directory")?;
    if file.file_name().is_some_and(|name| name == ".shoal.toml") {
        return Ok(ConfigFiles {
            worktree: Some(directory.to_owned()),
            repository: None,
        });
    }
    let named = |path: &Path, name: &str| path.file_name().is_some_and(|own| own == name);
    let owner = ((named(&file, "config.toml") || named(&file, "shared.toml"))
        && named(directory, repo::LOCAL_DIR))
    .then(|| directory.parent())
    .flatten();
    let Some(owner) = owner else {
        bail!(
            "{} is no config file Shoal reads: name the global config, shared/config.toml, \
             rex.lua, shared/rex.lua, a worktree's .shoal.toml or .shoal/config.toml, or a \
             repository's local or shared config",
            file.display()
        );
    };
    // A worktree's `.shoal/config.toml` and a repository directory's local
    // config share a name; only a worktree holds `.git`.
    Ok(match owner.join(".git").exists() {
        true if named(&file, "shared.toml") => {
            bail!(
                "{} is inside a worktree. Name the repository directory’s .shoal/shared.toml",
                file.display()
            );
        }
        true => ConfigFiles {
            worktree: Some(owner.to_owned()),
            repository: None,
        },
        false => ConfigFiles {
            worktree: None,
            repository: Some(owner.to_owned()),
        },
    })
}

fn canonical(path: &Path) -> Result<PathBuf> {
    std::fs::canonicalize(path).with_context(|| format!("read {}", path.display()))
}

/// A file's check: `read` is what it parsed into, unless a file it
/// combines with failed first.
struct Checked<T> {
    layer: FileLayer,
    path: PathBuf,
    read: Option<Result<T>>,
}

impl<T> Checked<T> {
    fn read(layer: FileLayer, path: PathBuf, parse: impl FnOnce(&str) -> Result<T>) -> Self {
        let read = read_text(&path).and_then(|text| parse(&text));
        Self {
            layer,
            path,
            read: Some(read),
        }
    }

    /// The file at `path`, parsed over this one's result once it has one.
    fn then<U>(
        &self,
        layer: FileLayer,
        path: PathBuf,
        parse: impl FnOnce(&str, &T) -> Result<U>,
    ) -> Checked<U> {
        let read = self
            .valid()
            .map(|below| read_text(&path).and_then(|text| parse(&text, below)));
        Checked { layer, path, read }
    }

    fn valid(&self) -> Option<&T> {
        self.read.as_ref()?.as_ref().ok()
    }

    fn report(&self) -> FileCheck {
        FileCheck {
            layer: self.layer,
            path: self.path.clone(),
            outcome: match &self.read {
                None => Outcome::Unchecked,
                Some(Ok(_)) => Outcome::Valid,
                Some(Err(error)) => Outcome::Invalid {
                    error: format!("{error:#}"),
                },
            },
        }
    }
}

type RepositoryLayer = (RepoConfig, modes::Files);

/// The repository layers over the global files, as the daemon resolves a
/// space's settings, once each of them reads.
fn combine(
    paths: &Paths,
    global: &Checked<Config>,
    worktree: Option<&Checked<RepositoryLayer>>,
    repository: Option<&Checked<RepoConfig>>,
    local: Option<&Checked<RepositoryLayer>>,
) -> Outcome {
    let layer = |checked: Option<&Checked<RepositoryLayer>>| match checked {
        None => Some(Default::default()),
        Some(checked) => checked.valid().cloned(),
    };
    let (Some(global), Some(worktree), Some(local)) =
        (global.valid(), layer(worktree), layer(local))
    else {
        return Outcome::Unchecked;
    };
    let ((worktree_file, worktree_template_files), (local_config, local_template_files)) =
        (worktree, local);
    let shared_repository = match repository {
        Some(file) => match file.valid() {
            Some(config) => config.clone(),
            None => return Outcome::Unchecked,
        },
        None => RepoConfig::default(),
    };
    let layers = ConfigLayers {
        shared_repository,
        worktree_file,
        local_config,
        worktree_template_files,
        local_template_files,
        ..Default::default()
    };
    match global.resolve_checked(&layers, paths) {
        Ok(_) => Outcome::Valid,
        Err(error) => Outcome::Invalid {
            error: format!("{error:#}"),
        },
    }
}

/// The text of the global file at `path` in the shape this Shoal reads,
/// upgraded in memory only; empty while there is no file.
fn read_text(path: &Path) -> Result<String> {
    let text = crate::fsutil::read_optional(path)
        .with_context(|| format!("read {}", path.display()))?
        .unwrap_or_default();
    Ok(crate::config_file::upgrade::upgrade(&text).unwrap_or(text))
}

#[cfg(test)]
mod tests;
