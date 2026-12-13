//! In remote mode, Podman's CLI talks to its default connection instead of
//! this user's service.
use std::path::PathBuf;

use serde::Deserialize;

use super::read;
use crate::{env::Environment, fsutil::off_runtime};

pub(super) async fn configured(environment: &Environment) -> Option<bool> {
    let mut texts = Vec::new();
    for file in config_files(environment).await {
        texts.extend(read(file).await);
    }
    remote(&texts)
}

/// Podman reads these in order, a later one's value overriding an earlier
/// one's: `CONTAINERS_CONF` alone where it is set, else the system's and then
/// the user's, each followed by its drop-in directory, and
/// `CONTAINERS_CONF_OVERRIDE` last.
async fn config_files(environment: &Environment) -> Vec<PathBuf> {
    let mut files = Vec::new();
    match environment
        .var_os("CONTAINERS_CONF")
        .filter(|file| !file.is_empty())
    {
        Some(file) => files.push(PathBuf::from(file)),
        None => {
            let mut dirs = vec![
                PathBuf::from("/usr/share/containers"),
                PathBuf::from("/etc/containers"),
            ];
            dirs.extend(user_config_dir(environment));
            for dir in dirs {
                files.push(dir.join("containers.conf"));
                files.extend(drop_ins(dir.join("containers.conf.d")).await);
            }
        }
    }
    let config_override = environment.var_os("CONTAINERS_CONF_OVERRIDE");
    files.extend((config_override.filter(|file| !file.is_empty())).map(PathBuf::from));
    files
}

/// The user's directory of `containers.conf`: under `XDG_CONFIG_HOME`, else
/// `~/.config`.
fn user_config_dir(environment: &Environment) -> Option<PathBuf> {
    let config = match environment
        .var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
    {
        Some(dir) => PathBuf::from(dir),
        None => environment.home().ok()?.join(".config"),
    };
    Some(config.join("containers"))
}

/// Podman reads drop-ins in the order of their names.
async fn drop_ins(dir: PathBuf) -> Vec<PathBuf> {
    let list = move || {
        let mut files: Vec<PathBuf> = (std::fs::read_dir(dir).into_iter().flatten())
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "conf")
            })
            .collect();
        files.sort();
        Ok(files)
    };
    off_runtime::run(list).await.unwrap_or_default()
}

/// The last `[engine] remote` that sets it decides. None where a file does
/// not parse, since the CLI's mode is then unknown.
fn remote(texts: &[String]) -> Option<bool> {
    #[derive(Deserialize)]
    struct Config {
        #[serde(default)]
        engine: Engine,
    }
    #[derive(Default, Deserialize)]
    struct Engine {
        remote: Option<bool>,
    }
    let mut remote = false;
    for text in texts {
        let config: Config = toml::from_str(text).ok()?;
        remote = config.engine.remote.unwrap_or(remote);
    }
    Some(remote)
}

#[cfg(test)]
mod tests;
