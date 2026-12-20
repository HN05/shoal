use super::{scopes::Scopes, selection::Entry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denial {
    NoEntry,
    NoSaveScope,
    AnotherScope,
    Committed,
    Uploading,
}

pub fn save_scope(scopes: &Scopes) -> Result<&str, Denial> {
    scopes.save.as_deref().ok_or(Denial::NoSaveScope)
}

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
