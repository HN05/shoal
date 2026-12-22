use std::path::{Path, PathBuf};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::{
    config::{self, Config, Effective, repo::ConfigLayers},
    fsutil::off_runtime,
    paths::Paths,
};

use super::LoadedFile;

pub(super) struct LoadedLayers {
    pub parsed: ConfigLayers,
    pub recovered: ConfigLayers,
}

pub(super) fn load(
    config: &Config,
    directory: Option<PathBuf>,
    worktree: &Path,
    file: LoadedFile,
) -> BoxFuture<'static, Result<Box<LoadedLayers>>> {
    let config = Box::new(config.clone());
    let file = Box::new(file);
    let path = config::repo::worktree_config_path(worktree);
    Box::pin(off_runtime::run(move || {
        let layers = read_layers(directory.as_deref(), path, *file)?;
        let recovered = config.recover_layers(&layers)?;
        Ok(Box::new(LoadedLayers {
            parsed: layers,
            recovered,
        }))
    }))
}

fn read_layers(
    directory: Option<&Path>,
    worktree_path: PathBuf,
    (worktree_file, worktree_template_files, mut diagnostics, signing_secrets): LoadedFile,
) -> Result<ConfigLayers> {
    let shared_path = directory.map(config::repo::shared_config_path);
    let (shared_repository, shared_diagnostics, shared_signing) = match shared_path.as_ref() {
        Some(path) => config::repo::read_shared(path)?,
        None => Default::default(),
    };
    let local_path = directory.map(config::repo::local_config_path);
    let (local_config, local_template_files, local_diagnostics, local_signing_secrets) =
        match directory {
            Some(directory) => config::repo::read_local(directory)?,
            None => Default::default(),
        };
    diagnostics.extend(shared_diagnostics);
    diagnostics.extend(local_diagnostics);
    let signing_secrets = [signing_secrets, shared_signing, local_signing_secrets]
        .into_iter()
        .flat_map(|excluded| {
            excluded
                .withheld(&local_config.secrets)
                .into_iter()
                .chain(excluded.withheld(&shared_repository.secrets))
        })
        .collect();
    Ok(ConfigLayers {
        worktree_file,
        shared_repository,
        shared_path,
        local_config,
        worktree_template_files,
        local_template_files,
        diagnostics,
        worktree_path: Some(worktree_path),
        local_path,
        signing_secrets,
        ..Default::default()
    })
}

pub(super) fn settings(
    config: &Config,
    layers: ConfigLayers,
) -> BoxFuture<'static, Result<Effective>> {
    read(config, layers, Config::resolve)
}

pub(super) fn with_templates(
    config: &Config,
    layers: ConfigLayers,
    paths: &Paths,
) -> BoxFuture<'static, Result<Effective>> {
    let paths = paths.clone();
    read(config, layers, move |config, layers| {
        config.resolve_with_template_files(layers, &paths)
    })
}

fn read<T: Send + 'static>(
    config: &Config,
    layers: ConfigLayers,
    resolve: impl FnOnce(&Config, &ConfigLayers) -> Result<T> + Send + 'static,
) -> BoxFuture<'static, Result<T>> {
    let config = Box::new(Config::clone(config));
    let layers = Box::new(layers);
    Box::pin(async move {
        let result = off_runtime::run(move || resolve(&config, &layers).map(Box::new)).await?;
        Ok(*result)
    })
}
