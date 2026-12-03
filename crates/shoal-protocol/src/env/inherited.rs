//! Reads the environment a process inherited, once, as its entry point
//! starts.
use std::{
    ffi::{OsStr, OsString},
    sync::LazyLock,
};

use super::Environment;

impl Environment {
    /// The environment this process inherited. Call it once, in the entry
    /// point, and pass the value down.
    pub fn inherited() -> Self {
        std::env::vars_os().collect()
    }
}

/// The `PATH` this process inherited, read once.
static SEARCH_PATH: LazyLock<OsString> =
    LazyLock::new(|| std::env::var_os("PATH").unwrap_or_default());

/// The `PATH` this process inherited: the one `Command::new` searches for a
/// program's name and the processes it starts inherit, so a lookup that
/// tells what they find searches it too.
pub fn inherited_path() -> &'static OsStr {
    &SEARCH_PATH
}
