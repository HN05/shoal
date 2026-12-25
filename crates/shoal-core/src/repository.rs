use anyhow::{Context, Result, ensure};
use futures_util::future::BoxFuture;
use shoal_selectors::Kind;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::Duration,
};

use crate::{
    forge::{
        ForgeRepo,
        items::{link::LinkKind, reference::ItemRef},
        repo::remote_url::RemoteUrl,
    },
    model::Repository,
    refusal::{Reason, Refusal},
};
use shoal_ids::repository_ids::{RepositoryId, RepositoryNumber};
pub use shoal_protocol::repository::*;

pub enum ChildRepository<'a> {
    Local(Option<&'a RepositoryId>),
    ToClone(&'a str),
}

impl<'a> ChildRepository<'a> {
    pub fn local_id(&self) -> Option<&'a RepositoryId> {
        match self {
            Self::Local(id) => *id,
            Self::ToClone(_) => None,
        }
    }
}

pub trait OriginReader: Send + Sync {
    /// A checkout's path never counts as its origin's URL.
    fn origin<'a>(&'a self, checkout: &'a Path) -> BoxFuture<'a, Result<Option<String>>>;
}

const ORIGIN_READ_LIMIT: Duration = Duration::from_secs(3);

/// Each origin is read when a lookup first needs it and kept for the rest of
/// one operation, which may look up several sources among the same registered
/// repositories.
pub struct Origins {
    reader: &'static dyn OriginReader,
    read: Mutex<HashMap<PathBuf, Option<String>>>,
}

impl Origins {
    pub fn new(reader: &'static dyn OriginReader) -> Self {
        Self {
            reader,
            read: Mutex::default(),
        }
    }

    pub async fn identity(&self, source: &str) -> Result<Option<String>> {
        Ok((self.source_url(source).await?).map(|url| OriginKey::of(&url).to_string()))
    }

    /// A request must answer even while a checkout's volume stopped answering,
    /// so an origin not read within [`ORIGIN_READ_LIMIT`] gives none.
    pub async fn identity_in_time(&self, source: &str) -> Option<String> {
        match tokio::time::timeout(ORIGIN_READ_LIMIT, self.identity(source)).await {
            Ok(Ok(key)) => key,
            _ => None,
        }
    }

    /// The URL of `source`'s origin, or none where it is not read within
    /// [`ORIGIN_READ_LIMIT`], as [`Self::identity_in_time`] reads it.
    pub async fn source_url_in_time(&self, source: &str) -> Option<String> {
        match tokio::time::timeout(ORIGIN_READ_LIMIT, self.source_url(source)).await {
            Ok(Ok(url)) => url,
            _ => None,
        }
    }

    pub async fn checkout_url(&self, checkout: &Path) -> Result<Option<String>> {
        self.of(checkout).await
    }

    pub async fn source_url(&self, source: &str) -> Result<Option<String>> {
        let path = Path::new(source);
        // On the blocking pool, so a checkout on a stalled volume holds no
        // runtime thread and a caller's time limit ends the wait.
        if crate::fsutil::off_runtime::exists(path).await? {
            self.of(path).await
        } else {
            Ok(Some(source.to_owned()))
        }
    }

    async fn of(&self, path: &Path) -> Result<Option<String>> {
        if let Some(origin) = self.lock().get(path) {
            return Ok(origin.clone());
        }
        let origin = self.reader.origin(path).await?;
        self.lock().insert(path.to_owned(), origin.clone());
        Ok(origin)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, Option<String>>> {
        self.read.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub async fn select<'a>(
    repositories: &'a [Repository],
    selector: impl Into<Selector>,
    origins: &Origins,
) -> Result<&'a Repository> {
    let selector = selector.into();
    if let Some(digits) = Kind::Repository.digits(selector.value()) {
        return by_number(repositories, selector.value(), digits);
    }
    if let Selector::Id(id) = &selector {
        return repositories
            .iter()
            .find(|repo| repo.id == *id)
            .ok_or_else(|| {
                let message =
                    format!("no registered repository has the ID {id}; see shoal repo ls");
                Refusal::new(Reason::NotFound, message).into()
            });
    }
    let value = selector.value();
    if let Some(repo) = repositories
        .iter()
        .find(|repo| repo.id == value || repo.source == value)
    {
        return Ok(repo);
    }
    let canonical = selector.path();
    let exact = repositories
        .iter()
        .find(|repo| repo.name.as_deref() == Some(value));
    let mut matches: Vec<_> = repositories
        .iter()
        .filter(|repo| {
            exact.is_some_and(|exact| exact.id == repo.id)
                || (exact.is_none() && repo.display_name() == value)
                || repo.path.to_str() == Some(value)
                || canonical.as_ref() == Some(&repo.path)
        })
        .collect();
    ensure!(
        matches.len() <= 1,
        "repository name is ambiguous: {value}; matches {}; use its ID, path, or source URL",
        matches
            .iter()
            .map(|repo| format!(
                "{} ({}, {})",
                repo.display_name(),
                repo.id,
                repo.path.display()
            ))
            .collect::<Vec<_>>()
            .join(", ")
    );
    if let Some(repo) = matches.pop() {
        return Ok(repo);
    }
    if (canonical.is_some() || RemoteUrl::parse(value).is_some())
        && let Some(repo) = find_by_identity(repositories, selector.source()?, origins)
            .await
            .with_context(|| match &canonical {
                Some(path) => format!(
                    "repository selector {value} was read as a path: {}",
                    path.display()
                ),
                None => format!("resolve repository selector: {value}"),
            })?
    {
        return Ok(repo);
    }
    if let Some(repo) = with_recorded_origin(repositories, value) {
        return Ok(repo);
    }
    if let Some(path) = &canonical
        && let Some(repo) = find_by_origin_path(repositories, path, origins).await
    {
        return Ok(repo);
    }
    let unregistered = NotRegistered {
        value: value.to_owned(),
        path: canonical,
        item: ItemOf::find(repositories, value, origins).await?,
    };
    Err(Refusal::because(Reason::NotFound, unregistered).into())
}

/// A miss refuses as [`NotRegistered`], so callers can still look for the
/// number on other machines.
fn by_number<'a>(
    repositories: &'a [Repository],
    selector: &str,
    digits: &str,
) -> Result<&'a Repository> {
    let number = digits.parse::<RepositoryNumber>().ok();
    (repositories.iter())
        .find(|repo| Some(repo.number) == number)
        .ok_or_else(|| {
            let unregistered = NotRegistered {
                value: selector.to_owned(),
                path: None,
                item: None,
            };
            Refusal::because(Reason::NotFound, unregistered).into()
        })
}

#[derive(Debug)]
pub struct NotRegistered {
    value: String,
    path: Option<std::path::PathBuf>,
    item: Option<ItemOf>,
}

impl NotRegistered {
    pub fn refused(error: &anyhow::Error) -> bool {
        Refusal::cause::<Self>(error).is_some()
    }
}

impl std::fmt::Display for NotRegistered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(item) = &self.item {
            return write!(
                f,
                "{} is {}, not a repository; {item}",
                self.value, item.kind
            );
        }
        if Kind::Repository.digits(&self.value).is_some() {
            return write!(
                f,
                "no registered repository has the number {}; see shoal repo ls",
                self.value
            );
        }
        write!(f, "repository is not registered: {}", self.value)?;
        if let Some(path) = &self.path {
            write!(f, " (read as a path: {})", path.display())?;
        }
        write!(f, "; run `shoal repo add <path-or-url>`")
    }
}

#[derive(Debug)]
struct ItemOf {
    kind: &'static str,
    repository: String,
    registered: Option<String>,
}

impl ItemOf {
    async fn find(
        repositories: &[Repository],
        value: &str,
        origins: &Origins,
    ) -> Result<Option<Self>> {
        let Ok(item) = value.parse::<ItemRef>() else {
            return Ok(None);
        };
        let kind = match item.kind() {
            LinkKind::Issue => "an issue URL",
            LinkKind::Pr => "a PR URL",
            LinkKind::Ci => "a CI run URL",
        };
        let repository = item.repository().repository_url();
        let registered = find_by_identity(repositories, &repository, origins).await?;
        Ok(Some(Self {
            kind,
            registered: registered.map(|repo| repo.display_name().to_owned()),
            repository,
        }))
    }
}

impl std::fmt::Display for ItemOf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.registered {
            Some(name) => write!(f, "name its repository instead: {name}"),
            None => write!(
                f,
                "its repository {} is not registered; run `shoal repo add {}`",
                self.repository, self.repository
            ),
        }
    }
}

impl std::error::Error for NotRegistered {}

/// An ID names a registered repository and digits select by number alone, so
/// neither names one. An item's URL ends in its number, so no repository URL is
/// taken for one, as a GitLab group named `tree` would be for a branch.
pub fn registrable(selector: &Selector) -> Option<&str> {
    let source = selector.source().ok()?;
    let accepted = Path::new(source).exists()
        || RemoteUrl::parse(source).is_some() && source.parse::<ItemRef>().is_err();
    accepted.then_some(source)
}

pub async fn find_by_identity<'a>(
    repositories: &'a [Repository],
    source: &str,
    origins: &Origins,
) -> Result<Option<&'a Repository>> {
    // Reading the source's identity costs Git a process.
    if repositories.is_empty() {
        return Ok(None);
    }
    let Some(source_identity) = origins.identity(source).await? else {
        return Ok(None);
    };
    for repo in repositories {
        if origins.identity(&repo.source).await?.as_ref() == Some(&source_identity) {
            return Ok(Some(repo));
        }
    }
    Ok(None)
}

async fn find_by_origin_path<'a>(
    repositories: &'a [Repository],
    path: &Path,
    origins: &Origins,
) -> Option<&'a Repository> {
    for repo in repositories {
        let Ok(Some(origin)) = origins.of(&repo.path).await else {
            continue;
        };
        let origin = origin.strip_prefix("file://").unwrap_or(&origin);
        // Git reads a relative origin from the checkout.
        if std::fs::canonicalize(repo.path.join(origin)).is_ok_and(|origin| origin == path) {
            return Some(repo);
        }
    }
    None
}

/// The registration whose recorded origin has the key `origin`, as other
/// machines' reports and requests name it.
pub fn with_origin<'a>(repos: &'a [Repository], origin: &OriginKey) -> Option<&'a Repository> {
    (repos.iter()).find(|repo| repo.origin_key().as_ref() == Some(origin))
}

/// The registration whose recorded origin is the remote URL `url`, for a
/// checkout whose source names another place.
pub fn with_recorded_origin<'a>(repos: &'a [Repository], url: &str) -> Option<&'a Repository> {
    is_remote_url(url).then(|| with_origin(repos, &OriginKey::of(url)))?
}

pub async fn registered_for_item<'a>(
    repos: &'a [Repository],
    item: &ItemRef,
    origins: &Origins,
) -> Result<Option<&'a Repository>> {
    let forge = item.repository().clone();
    match with_remote(repos, forge, "--repo <ID>", origins).await {
        Ok(repo) => Ok(Some(repo)),
        Err(error) if error.is::<UnregisteredRemote>() => Ok(None),
        Err(error) => Err(error),
    }
}

#[derive(Debug)]
pub struct UnregisteredRemote(pub ForgeRepo);

impl std::fmt::Display for UnregisteredRemote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "no registered repository has the remote {}/{}; register it with `shoal repo add {}` and retry",
            self.0.host,
            self.0.path,
            self.0.repository_url()
        )
    }
}

impl std::error::Error for UnregisteredRemote {}

pub async fn with_remote<'a>(
    repos: &'a [Repository],
    forge: ForgeRepo,
    retry: &str,
    origins: &Origins,
) -> Result<&'a Repository> {
    let mut matches = Vec::new();
    for repo in repos {
        let Some(remote) = origins.source_url(&repo.source).await? else {
            continue;
        };
        if forge.is_remote(&remote) {
            matches.push(repo);
        }
    }
    match matches.as_slice() {
        [repo] => Ok(repo),
        [] => Err(UnregisteredRemote(forge).into()),
        _ => anyhow::bail!(
            "several registered repositories share the remote {}/{}; use `{retry}`",
            forge.host,
            forge.path
        ),
    }
}

pub fn at_root<'a>(
    root: &Path,
    repos: &'a [Repository],
    workspaces: &'a [crate::model::Workspace],
) -> Option<&'a shoal_ids::repository_ids::RepositoryId> {
    if let Some(repo) = repos.iter().find(|repo| repo.path == root) {
        return Some(&repo.id);
    }
    (workspaces.iter())
        .find(|workspace| workspace.path == root)
        .map(|workspace| workspace.repository_id())
}

pub fn named(value: String) -> Result<Selector> {
    named_in(value, None)
}

pub fn named_in(value: String, directory: Option<&Path>) -> Result<Selector> {
    let candidate =
        directory.map_or_else(|| Path::new(&value).to_owned(), |base| base.join(&value));
    if candidate.exists() {
        let path = std::fs::canonicalize(&candidate)?;
        path.to_str().context("repository path is not UTF-8")?;
        Ok(Selector::Path { value, path })
    } else {
        Ok(value.into())
    }
}

#[cfg(test)]
mod tests;
