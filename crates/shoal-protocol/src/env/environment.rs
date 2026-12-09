use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    path::PathBuf,
    sync::Arc,
};

use anyhow::{Context as _, Result};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Environment {
    variables: Arc<BTreeMap<OsString, OsString>>,
}

impl Environment {
    pub fn var_os(&self, name: impl AsRef<OsStr>) -> Option<&OsStr> {
        self.variables.get(name.as_ref()).map(OsString::as_os_str)
    }

    pub fn var(&self, name: impl AsRef<OsStr>) -> Option<&str> {
        self.var_os(name)?.to_str()
    }

    pub fn nonempty(&self, name: impl AsRef<OsStr>) -> Option<&str> {
        self.var(name).filter(|value| !value.is_empty())
    }

    pub fn is_set(&self, name: impl AsRef<OsStr>) -> bool {
        self.var_os(name).is_some()
    }

    pub fn is_nonempty(&self, name: impl AsRef<OsStr>) -> bool {
        self.var_os(name).is_some_and(|value| !value.is_empty())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&OsStr, &OsStr)> {
        (self.variables.iter()).map(|(name, value)| (name.as_os_str(), value.as_os_str()))
    }

    pub fn names(&self) -> impl Iterator<Item = &OsStr> {
        self.variables.keys().map(OsString::as_os_str)
    }

    pub fn path(&self) -> &OsStr {
        self.var_os("PATH").unwrap_or_default()
    }

    pub fn home(&self) -> Result<PathBuf> {
        (self.var_os("HOME").map(PathBuf::from)).context("HOME is not set")
    }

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
