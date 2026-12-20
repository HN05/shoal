use std::{fs, path::Path};

use anyhow::{Context, Result};

use super::assemble::Files;

/// Each regular `<name>.md` file in `folder`. Links stay out, since one
/// could lead outside the source, and so do names a tool could not take.
pub(crate) fn files(folder: &Path) -> Result<Files> {
    let entries = fs::read_dir(folder).with_context(|| format!("read {}", folder.display()))?;
    let mut files = Files::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("read {}", folder.display()))?;
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str().and_then(|name| name.strip_suffix(".md")) else {
            continue;
        };
        if name.starts_with('.') || !entry.file_type()?.is_file() {
            continue;
        }
        if let Err(error) = shoal_protocol::validate::name("instruction file", name) {
            shoal_daemon_base::log!("instructions in {}: {error:#}", folder.display());
            continue;
        }
        let path = entry.path();
        let text = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        files.insert(name.to_owned(), text);
    }
    Ok(files)
}

#[cfg(test)]
mod tests;
