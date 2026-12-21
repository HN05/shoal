use std::{
    fmt::Write as _,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use shoal_core::{
    config::RexLayer,
    fsutil::atomic::{Permissions, ReplaceOptions, replace_atomically},
};
use shoal_protocol::config::check::{FileCheck, Outcome};
use shoal_subprocess::Run;
use tokio::process::Command;

use super::{release, server, usable};

const ENTRY: &str = "init.lua";

/// Each layer sees only its own directory's modules, so two layers may each
/// have a module of one name. A layer that fails is skipped, so a server that
/// starts with a broken file still loads the other layers.
const LOADER: &str = r#"-- Shoal writes this file. Edit rex.lua or shared/rex.lua in Shoal's config directory.
local defaults = package.path

local function layer(directory, file)
  local found = io.open(file, "r")
  if found == nil then
    return
  end
  found:close()
  local loaded = {}
  for name in pairs(package.loaded) do
    loaded[name] = true
  end
  package.path = directory .. "/?.lua;" .. directory .. "/?/init.lua;" .. defaults
  local ok, problem = pcall(dofile, file)
  package.path = defaults
  for name in pairs(package.loaded) do
    if not loaded[name] then
      package.loaded[name] = nil
    end
  end
  if not ok and rex.log then
    rex.log("Shoal skipped " .. file .. ": " .. tostring(problem))
  end
end
"#;

/// The file the dedicated server loads: Shoal's defaults, then each of
/// `layers` that exists when Rex reads it.
pub(crate) fn entry(layers: &[RexLayer]) -> Result<String> {
    let mut text = String::from(LOADER);
    for layer in layers {
        let directory = layer
            .path
            .parent()
            .context("a Rex layer has no directory")?;
        if directory
            .as_os_str()
            .as_bytes()
            .iter()
            .any(|byte| b";?".contains(byte))
        {
            bail!(
                "Rex cannot load modules beside {}, since its directory's path contains ; or ?",
                layer.path.display()
            );
        }
        let (directory, file) = (lua_string(directory), lua_string(&layer.path));
        writeln!(text, "layer({directory}, {file})")?;
    }
    Ok(text)
}

/// `path` as a Lua string literal, its bytes as they are.
fn lua_string(path: &Path) -> String {
    let mut literal = String::from("\"");
    for &byte in path.as_os_str().as_bytes() {
        match byte {
            b'"' | b'\\' => {
                literal.push('\\');
                literal.push(char::from(byte));
            }
            b' '..=b'~' => literal.push(char::from(byte)),
            _ => {
                let _ = write!(literal, "\\{byte:03}");
            }
        }
    }
    literal.push('"');
    literal
}

/// Write the entry of `state`'s dedicated server for `layers`, check the
/// layers with the running server's Rex, else the installed release, and
/// have a running server read the entry. An error in a layer fails before
/// the reload, so the server keeps its previous config. `dedicated` writes
/// the entry even before any server ran for `state`.
pub async fn apply(state: &Path, layers: &[RexLayer], dedicated: bool) -> Result<()> {
    let root = state.join("rex");
    if !dedicated && !root.is_dir() {
        return Ok(());
    }
    write_entry(&root, layers).await?;
    let running = server::running(state).await?;
    let binary = match &running {
        Some(endpoint) => Some(endpoint.binary.clone()),
        None => installed(state).await?,
    };
    if let Some(binary) = binary {
        let errors: Vec<_> = (layer_errors(&binary, &root, layers).await.into_iter())
            .flat_map(|(layer, errors)| errors.into_iter().map(|error| naming(layer, error)))
            .collect();
        ensure!(
            errors.is_empty(),
            "Shoal's Rex server keeps its previous config. Fix these errors, then run shoal \
             config reload:\n{}",
            errors.join("\n")
        );
    }
    match running {
        Some(endpoint) => reload(&endpoint, &root).await,
        None => Ok(()),
    }
}

async fn reload(endpoint: &server::Endpoint, root: &Path) -> Result<()> {
    let mut command = rex(&endpoint.binary, root);
    command
        .arg("--server")
        .arg(&endpoint.socket)
        .args(["config", "reload"]);
    Run::new(command)
        .timeout(Duration::from_secs(30))
        .checked()
        .await
        .context("reload the dedicated Rex server's config")?;
    Ok(())
}

async fn write_entry(root: &Path, layers: &[RexLayer]) -> Result<PathBuf> {
    let text = entry(layers)?;
    let root = root.to_owned();
    tokio::task::spawn_blocking(move || {
        server::create_root(&root)?;
        let path = root.join(ENTRY);
        let options = ReplaceOptions {
            permissions: Permissions::Mode(0o600),
            sync: false,
        };
        replace_atomically(&path, text.as_bytes(), options)
            .with_context(|| format!("write {}", path.display()))?;
        Ok(path)
    })
    .await?
}

/// A check of each of `layers` that exists, by the newest Rex release
/// installed for `state`; none while none is.
pub async fn check_layers(state: &Path, layers: &[RexLayer]) -> Result<Option<Vec<FileCheck>>> {
    let Some(binary) = installed(state).await? else {
        return Ok(None);
    };
    let found = layer_errors(&binary, &state.join("rex"), layers).await;
    let checks = (found.into_iter()).map(|(layer, errors)| FileCheck {
        layer: layer.source.into(),
        path: layer.path.clone(),
        outcome: match errors.is_empty() {
            true => Outcome::Valid,
            false => Outcome::Invalid {
                error: errors.join("\n"),
            },
        },
    });
    Ok(Some(checks.collect()))
}

/// The errors Rex finds in each of `layers` that exists, including a check
/// that could not run. Each layer is checked alone, since Rex 1.0.1 names
/// no file for an error in a module that a layer loads.
async fn layer_errors<'a>(
    binary: &Path,
    root: &Path,
    layers: &'a [RexLayer],
) -> Vec<(&'a RexLayer, Vec<String>)> {
    let mut found = Vec::new();
    for layer in layers.iter().filter(|layer| layer.path.is_file()) {
        let errors = (check(binary, root, &layer.path).await)
            .unwrap_or_else(|error| vec![format!("{error:#}")]);
        found.push((layer, errors));
    }
    found
}

/// `error` with the layer's file, unless Rex named that file.
fn naming(layer: &RexLayer, error: String) -> String {
    let path = layer.path.display().to_string();
    match error.contains(&path) {
        true => error,
        false => format!("{path}: {error}"),
    }
}

/// The errors Rex reports in loading `file`. Rex runs with the server's
/// directory `root` as its home, away from the user's own Rex.
async fn check(binary: &Path, root: &Path, file: &Path) -> Result<Vec<String>> {
    let mut command = rex(binary, root);
    command.args(["config", "check", "--json"]).arg(file);
    let output = Run::new(command)
        .timeout(Duration::from_secs(30))
        .capture()
        .await
        .with_context(|| format!("check {} with Rex", file.display()))?;
    let report: Report = serde_json::from_slice(&output.stdout).with_context(|| {
        format!(
            "Rex could not check {}: {}",
            file.display(),
            shoal_subprocess::diagnostic(&output.stderr)
        )
    })?;
    Ok((report.diagnostics.into_iter())
        .filter(|diagnostic| diagnostic.severity == "error")
        .map(|diagnostic| diagnostic.message)
        .collect())
}

fn rex(binary: &Path, home: &Path) -> Command {
    let mut command = Command::new(binary);
    command
        .env_clear()
        .env("HOME", home)
        .arg("--autostart=false");
    command
}

#[derive(Deserialize)]
struct Report {
    #[serde(default)]
    diagnostics: Vec<Diagnostic>,
}

#[derive(Deserialize)]
struct Diagnostic {
    severity: String,
    message: String,
}

/// The newest compatible Rex release installed under `state`, none on a
/// platform without one.
async fn installed(state: &Path) -> Result<Option<PathBuf>> {
    let Ok(release) = release::pinned() else {
        return Ok(None);
    };
    let cache = state.join("rex/releases");
    for hash in std::iter::once(&release.binary).chain(&release.compatible) {
        let binary = cache.join(hash).join(super::PROGRAM);
        if usable(binary.clone(), hash.clone()).await? {
            return Ok(Some(binary));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests;
