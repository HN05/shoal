use std::{collections::BTreeMap, path::Path};

/// How many of the processes `pids` run each program, by executable name
/// alone. A process that ended, or whose executable does not read, counts
/// under none.
pub fn programs(pids: impl IntoIterator<Item = u32>) -> BTreeMap<String, u32> {
    let mut programs = BTreeMap::new();
    let names = (pids.into_iter()).filter_map(|pid| program(&super::identity::executable(pid)?));
    for name in names {
        *programs.entry(name).or_default() += 1;
    }
    programs
}

/// The name of the program at `executable`: its file name, without the mark
/// Linux adds once the file was replaced or deleted.
fn program(executable: &Path) -> Option<String> {
    let name = executable.file_name()?.to_string_lossy();
    Some(name.strip_suffix(" (deleted)").unwrap_or(&name).to_owned())
}

#[cfg(test)]
mod tests;
