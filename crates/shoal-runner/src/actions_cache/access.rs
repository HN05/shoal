use super::{scopes::Scopes, selection::Entry};

/// Why a job may not act on an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denial {
    NoEntry,
    /// The job's run names no ref, so it saves nothing.
    NoSaveScope,
    /// The entry belongs to a ref the job does not act on.
    AnotherScope,
    Committed,
    Uploading,
}

/// The scope a job of `scopes` saves its entries under.
pub fn save_scope(scopes: &Scopes) -> Result<&str, Denial> {
    scopes.save.as_deref().ok_or(Denial::NoSaveScope)
}

/// Whether a job of `scopes` may upload to or commit `entry`: one it
/// reserved under its own scope, not yet committed.
pub fn writable(scopes: &Scopes, entry: Option<Entry>) -> Result<Entry, Denial> {
    let entry = entry.ok_or(Denial::NoEntry)?;
    if Some(entry.scope.as_str()) != scopes.save.as_deref() {
        return Err(Denial::AnotherScope);
    }
    if entry.complete {
        return Err(Denial::Committed);
    }
    Ok(entry)
}

/// Whether a job of `scopes` may download `entry`: a committed one in a
/// scope it restores from.
pub fn restorable(scopes: &Scopes, entry: Option<Entry>) -> Result<Entry, Denial> {
    let entry = entry.ok_or(Denial::NoEntry)?;
    if !scopes.restore.contains(&entry.scope) {
        return Err(Denial::AnotherScope);
    }
    if !entry.complete {
        return Err(Denial::Uploading);
    }
    Ok(entry)
}

#[cfg(test)]
mod tests;
