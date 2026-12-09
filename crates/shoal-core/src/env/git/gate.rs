//! The records in which the push gate keeps the variables that chose Git's
//! system config file before it, and the changes that restore them for a
//! Git that must reach the real remote. See `docs/design/permissions.md`.
use std::ffi::{OsStr, OsString};

use shoal_protocol::env::{UNGATED_GIT_CONFIG_NOSYSTEM, UNGATED_GIT_CONFIG_SYSTEM};

/// The variable that names Git's system config file.
pub const SYSTEM: &str = "GIT_CONFIG_SYSTEM";
/// The variable that turns Git's system config file off.
pub const NO_SYSTEM: &str = "GIT_CONFIG_NOSYSTEM";

/// Each variable that chooses Git's system config file, with the one in
/// which a gate records its value.
const SELECTORS: [(&str, &str); 2] = [
    (SYSTEM, UNGATED_GIT_CONFIG_SYSTEM),
    (NO_SYSTEM, UNGATED_GIT_CONFIG_NOSYSTEM),
];

/// A selector's `value` as a gate records it: `=` and the value, or `-`
/// for none.
pub fn record(value: Option<&OsStr>) -> OsString {
    match value {
        Some(value) => {
            let mut record = OsString::from("=");
            record.push(value);
            record
        }
        None => "-".into(),
    }
}

/// The selector value `record` holds, as [`record`] wrote it; none where
/// it holds no such record.
pub fn recorded(record: &OsStr) -> Option<Option<OsString>> {
    use std::os::unix::ffi::OsStrExt as _;
    match record.as_bytes().split_first()? {
        (b'=', value) => Some(Some(OsStr::from_bytes(value).to_owned())),
        (b'-', []) => Some(None),
        _ => None,
    }
}

/// The variables to set, or remove as `None`, so that a command that sets
/// those `set` gives over those `inherited` gives chooses its system config
/// file by the selectors its gate recorded. A gate the command's own
/// launch set gives way entirely; one it
/// inherits only where the command sets no selector of its own.
pub fn ungating(
    set: impl Fn(&str) -> Option<Option<OsString>>,
    inherited: impl Fn(&str) -> Option<OsString>,
) -> Vec<(&'static str, Option<OsString>)> {
    let own_gate = set(UNGATED_GIT_CONFIG_SYSTEM).is_some();
    let mut changes = Vec::new();
    for (selector, record) in SELECTORS {
        let value = set(record).unwrap_or_else(|| inherited(record));
        let Some(recorded) = value.and_then(|value| recorded(&value)) else {
            continue;
        };
        changes.push((record, None));
        if own_gate || set(selector).is_none() {
            changes.push((selector, recorded));
        }
    }
    changes
}

#[cfg(test)]
mod tests;
