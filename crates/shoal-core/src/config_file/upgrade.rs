//! Rewriting what an earlier Shoal wrote into a global config file into the
//! shape this one reads, so each reader parses one shape: `[machine]
//! keep_awake` took a boolean, `true` meaning `"on"` and `false` `"off"`, and
//! `auto_update` was a key of `[machine.hub]`.
//! A file Shoal may not write, as a development build leaves the user's own
//! files, or whose edit lock is held, keeps what it says and fails to load
//! until a later read rewrites it; a reader that holds the lock rewrites it
//! first.
use std::path::Path;

use anyhow::{Context, Result};
use toml_edit::{DocumentMut, Value};

use crate::fsutil;

/// The global config file at `path`, whose text is `text`, in the shape
/// this Shoal reads, saved so when it was not; `text` when it cannot be
/// saved.
pub(crate) fn upgraded(path: &Path, text: String) -> String {
    if upgrade(&text).is_none() {
        return text;
    }
    save(path).unwrap_or(text)
}

/// Upgrade the file at `path` while holding its edit lock, so a concurrent
/// edit is kept, and return what it holds now; refused while another
/// holds the lock, which may be this reader's own caller.
fn save(path: &Path) -> Result<String> {
    let _lock = super::try_lock(path)?.context("the config is being edited")?;
    upgrade_held(path)
}

/// Upgrade the file at `path`, whose edit lock the caller holds, and
/// return what it holds now.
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

/// `text` with an earlier Shoal's values rewritten, none when it has none
/// or is no TOML.
pub(crate) fn upgrade(text: &str) -> Option<String> {
    if !text.contains("keep_awake") && !text.contains("auto_update") {
        return None;
    }
    let mut document: DocumentMut = text.parse().ok()?;
    let leveled = level_keep_awake(&mut document).is_some();
    let moved = move_auto_update(&mut document).is_some();
    (leveled || moved).then(|| document.to_string())
}

/// Rewrite a boolean `[machine] keep_awake` as its level.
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

/// Move `[machine.hub] auto_update` to `[machine]`, where a value already
/// there wins.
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

#[cfg(test)]
mod tests;
