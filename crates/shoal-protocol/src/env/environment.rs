//! The environment a process inherited, which it reads once at startup and
//! passes down to the operations that read a variable of it.
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    path::PathBuf,
    sync::Arc,
};

use anyhow::{Context as _, Result};

/// The variables a process inherited. Its entry point reads them once with
/// [`Environment::inherited`]; tests build one from the variables an
/// operation reads.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Environment {
    variables: Arc<BTreeMap<OsString, OsString>>,
}

impl Environment {
    /// Variable `name`, set or empty.
    pub fn var_os(&self, name: impl AsRef<OsStr>) -> Option<&OsStr> {
        self.variables.get(name.as_ref()).map(OsString::as_os_str)
    }

    /// Variable `name` where it is set to UTF-8.
    pub fn var(&self, name: impl AsRef<OsStr>) -> Option<&str> {
        self.var_os(name)?.to_str()
    }

    /// Variable `name` where it is set to nonempty UTF-8.
    pub fn nonempty(&self, name: impl AsRef<OsStr>) -> Option<&str> {
        self.var(name).filter(|value| !value.is_empty())
    }

    /// Whether variable `name` is set, even empty.
    pub fn is_set(&self, name: impl AsRef<OsStr>) -> bool {
        self.var_os(name).is_some()
    }

    /// Whether variable `name` is set and nonempty.
    pub fn is_nonempty(&self, name: impl AsRef<OsStr>) -> bool {
        self.var_os(name).is_some_and(|value| !value.is_empty())
    }

    /// Each variable with its value.
    pub fn iter(&self) -> impl Iterator<Item = (&OsStr, &OsStr)> {
        (self.variables.iter()).map(|(name, value)| (name.as_os_str(), value.as_os_str()))
    }

    /// The name of each variable.
    pub fn names(&self) -> impl Iterator<Item = &OsStr> {
        self.variables.keys().map(OsString::as_os_str)
    }

    /// `PATH`, empty where unset.
    pub fn path(&self) -> &OsStr {
        self.var_os("PATH").unwrap_or_default()
    }

    /// `HOME`, which every Shoal path starts from.
    pub fn home(&self) -> Result<PathBuf> {
        (self.var_os("HOME").map(PathBuf::from)).context("HOME is not set")
    }

    /// This environment with `variables` set in place of what it held.
    pub fn with<K: Into<OsString>, V: Into<OsString>>(
        &self,
        variables: impl IntoIterator<Item = (K, V)>,
    ) -> Self {
        let mut all = (*self.variables).clone();
        all.extend((variables.into_iter()).map(|(name, value)| (name.into(), value.into())));
        Self {
            variables: Arc::new(all),
        }
    }

    /// This environment without `names`.
    pub fn without<N: AsRef<OsStr>>(&self, names: impl IntoIterator<Item = N>) -> Self {
        let mut all = (*self.variables).clone();
        for name in names {
            all.remove(name.as_ref());
        }
        Self {
            variables: Arc::new(all),
        }
    }
}

impl<K: Into<OsString>, V: Into<OsString>> FromIterator<(K, V)> for Environment {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(variables: I) -> Self {
        Self::default().with(variables)
    }
}

/// Lists the names alone: values such as a scope token or a secret never
/// reach a log.
impl std::fmt::Debug for Environment {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_set().entries(self.names()).finish()
    }
}

#[cfg(test)]
mod tests;
