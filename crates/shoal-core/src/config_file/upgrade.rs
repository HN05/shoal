//! A file Shoal may not write, as a development build leaves the user's own
//! files, or whose edit lock is held, keeps what it says and fails to load
//! until a later read rewrites it; a reader that holds the lock rewrites it
//! first.
use std::path::Path;

use anyhow::{Context, Result};
use toml_edit::{DocumentMut, Value};

use crate::fsutil;

pub(crate) fn move_shared(previous: &Path, current: &Path) -> Result<()> {
    if !previous.try_exists()? {
        return Ok(());
    }
    let _lock = super::lock(previous)?;
    if !previous.try_exists()? {
        return Ok(());
    }
    super::refuse_user_config(current)?;
    let directory = current.parent().context("shared config has no directory")?;
    std::fs::create_dir_all(directory)
        .with_context(|| format!("create {}", directory.display()))?;
    anchor_symlink(previous)?;
    std::fs::rename(previous, current)
        .with_context(|| format!("move {} to {}", previous.display(), current.display()))
}

fn anchor_symlink(previous: &Path) -> Result<()> {
    if !previous.symlink_metadata()?.is_symlink() {
        return Ok(());
    }
    let target = std::fs::read_link(previous)?;
    if target.is_absolute() {
        return Ok(());
    }
    let parent = previous
        .parent()
        .context("shared config has no directory")?;
    let staging = tempfile::tempdir_in(parent)?;
    let link = staging.path().join("link");
    std::os::unix::fs::symlink(std::path::absolute(parent)?.join(target), &link)?;
    std::fs::rename(link, previous)?;
    Ok(())
}

pub(crate) fn upgraded(path: &Path, text: String) -> String {
    if upgrade(&text).is_none() {
        return text;
    }
    save(path).unwrap_or(text)
}

fn save(path: &Path) -> Result<String> {
    let _lock = super::try_lock(path)?.context("the config is being edited")?;
    upgrade_held(path)
}

pub(crate) fn upgrade_held(path: &Path) -> Result<String> {
    let text = fsutil::read_optional(path)
        .with_context(|| format!("read {}", path.display()))?
        .unwrap_or_default();
    let Some(upgraded) = upgrade(&text) else {
        return Ok(text);
    };
    super::replace(path.to_owned(), &upgraded)?;
    Ok(upgraded)
}

pub(crate) fn upgrade(text: &str) -> Option<String> {
    if !["keep_awake", "auto_update", "cpu"]
        .iter()
        .any(|key| text.contains(key))
    {
        return None;
    }
    let mut document: DocumentMut = text.parse().ok()?;
    let leveled = level_keep_awake(&mut document).is_some();
    let moved = move_auto_update(&mut document).is_some();
    let dropped = drop_cpu_stops(&mut document);
    (leveled || moved || dropped).then(|| document.to_string())
}

fn level_keep_awake(document: &mut DocumentMut) -> Option<()> {
    let value = (document.get_mut("machine")?.get_mut("keep_awake")?).as_value_mut()?;
    let level = match value.as_bool()? {
        true => "on",
        false => "off",
    };
    let decor = value.decor().clone();
    *value = Value::from(level);
    *value.decor_mut() = decor;
    Some(())
}

fn move_auto_update(document: &mut DocumentMut) -> Option<()> {
    let machine = document.get_mut("machine")?.as_table_like_mut()?;
    let hub = machine.get_mut("hub")?.as_table_like_mut()?;
    let setting = hub.remove("auto_update")?;
    if hub.is_empty()
        && let Some(table) = machine.get_mut("hub")?.as_table_mut()
    {
        table.set_implicit(true);
    }
    if machine.get("auto_update").is_none() {
        machine.insert("auto_update", setting);
    }
    if let Some(table) = document.get_mut("machine")?.as_table_mut() {
        table.set_implicit(false);
    }
    Some(())
}

fn drop_cpu_stops(document: &mut DocumentMut) -> bool {
    let Some(overload) = document
        .get_mut("machine")
        .and_then(|machine| machine.get_mut("overload"))
        .and_then(|overload| overload.as_table_like_mut())
    else {
        return false;
    };
    let mut dropped = false;
    for (table, keys) in [
        ("cpu", &["used_percent", "sustained_seconds"][..]),
        ("recovery", &["cpu_used_percent"][..]),
    ] {
        if let Some(table) = overload
            .get_mut(table)
            .and_then(|table| table.as_table_like_mut())
        {
            for key in keys {
                dropped |= table.remove(key).is_some();
            }
        }
    }
    dropped
}

#[cfg(test)]
mod tests;
