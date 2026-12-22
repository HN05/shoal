//! The push gate's Git: the system config file whose URL rewrites send an
//! agent's pushes to `git-remote-shoal`, the push gate's remote helper, and
//! the Git commands that helper runs without them, so they reach the real
//! remote. See `docs/design/permissions.md`.
use std::{
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    process::Stdio,
};

use crate::env::{
    Environment,
    git::gate::{NO_SYSTEM, SYSTEM, record, recorded, ungating},
};
use anyhow::{Context, Result};
use shoal_protocol::env::{UNGATED_GIT_CONFIG_NOSYSTEM, UNGATED_GIT_CONFIG_SYSTEM};
use shoal_refs::CommitId;
use tokio::process::Command;

/// The transport the rewritten URLs name: Git runs `git-remote-shoal` for
/// a URL that starts with it.
const TRANSPORT: &str = "shoal::";

/// Where a denied push goes: a path no repository holds, so Git refuses the
/// push and names it.
const DENIED: &str = "/shoal-denies-pushes-here/";

/// A system config file, for Git in place of `image_system`, that sends
/// every push from `worktree`'s repository to a path no repository holds:
/// for work that the gate's helper cannot reach, such as a container's,
/// whose pushes the gate denies. The gate's rewrites cover the remotes' URLs
/// and hosts, an explicit push URL included, and an empty prefix every
/// other URL. Git reads the system file first, so they win every tie with
/// the repository's own, and the file includes `image_system` after them.
pub async fn denying_config(worktree: &Path, image_system: &Path) -> Result<String> {
    let mut rewrites = rewrites_of(&super::remote_urls(worktree).await?)?;
    rewrites.push(Rewrite {
        url: String::new(),
        uses: Uses::Pushes,
    });
    render((&rewrites, DENIED), Some(image_system))
}

/// Git reads the system file first, and of equally long prefixes
/// takes the first configured, so the rewrites win every tie with the
/// user's own.
#[derive(Debug)]
pub struct SystemConfig {
    rewrites: Vec<Rewrite>,
}

impl SystemConfig {
    pub async fn of(worktree: &Path) -> Result<Option<Self>> {
        let rewrites = rewrites_of(&super::remote_urls(worktree).await?)?;
        Ok((!rewrites.is_empty()).then_some(Self { rewrites }))
    }

    pub fn apply(&self, command: &mut Command, path: &Path, env: &Environment) -> Result<()> {
        let selectors = Selectors::of_command(command, env);
        let ungated = selectors.file_for(command, env)?;
        self.write(path, ungated.as_deref())?;
        selectors.give_way_to(command, path);
        Ok(())
    }

    fn write(&self, path: &Path, ungated: Option<&Path>) -> Result<()> {
        let contents = render((&self.rewrites, TRANSPORT), ungated)?;
        std::fs::write(path, contents)
            .with_context(|| format!("write the push gate's {}", path.display()))
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Selectors {
    system: Option<OsString>,
    no_system: Option<OsString>,
}

impl Selectors {
    fn of(
        set: impl Fn(&str) -> Option<Option<OsString>>,
        inherited: impl Fn(&str) -> Option<OsString>,
    ) -> Self {
        let selector = |name: &str, record: &str| {
            set(name).unwrap_or_else(|| {
                let recorded = inherited(record).and_then(|value| recorded(&value));
                recorded.unwrap_or_else(|| inherited(name))
            })
        };
        Self {
            system: selector(SYSTEM, UNGATED_GIT_CONFIG_SYSTEM),
            no_system: selector(NO_SYSTEM, UNGATED_GIT_CONFIG_NOSYSTEM),
        }
    }

    fn of_command(command: &Command, env: &Environment) -> Self {
        Self::of(
            |name| super::config_env::set(command, name),
            |name| env.var_os(name).map(ToOwned::to_owned),
        )
    }

    fn file_for(&self, command: &Command, env: &Environment) -> Result<Option<PathBuf>> {
        let directory = command_directory(command)?;
        let search_path = super::config_env::variable(command, "PATH", env).unwrap_or_default();
        let search_path = search_path_in(&directory, &search_path);
        self.file(&directory, || {
            crate::env::git::system_config_of_git_on(&search_path)
        })
    }

    fn give_way_to(&self, command: &mut Command, gate: &Path) {
        command
            .env(SYSTEM, gate)
            .env_remove(NO_SYSTEM)
            .env(UNGATED_GIT_CONFIG_SYSTEM, record(self.system.as_deref()))
            .env(
                UNGATED_GIT_CONFIG_NOSYSTEM,
                record(self.no_system.as_deref()),
            );
    }

    fn file(
        &self,
        directory: &Path,
        own: impl FnOnce() -> Option<PathBuf>,
    ) -> Result<Option<PathBuf>> {
        if crate::env::git::disables_system_config(self.no_system.clone()) {
            return Ok(None);
        }
        if let Some(named) = &self.system {
            return Ok((!named.is_empty()).then(|| directory.join(named)));
        }
        let own = own().context("Git names no system config file")?;
        Ok(Some(own))
    }
}

fn command_directory(command: &Command) -> io::Result<PathBuf> {
    match command.as_std().get_current_dir() {
        Some(directory) => std::path::absolute(directory),
        None => std::env::current_dir(),
    }
}

fn search_path_in(directory: &Path, search_path: &OsStr) -> OsString {
    let entries = std::env::split_paths(search_path).map(|entry| directory.join(entry));
    std::env::join_paths(entries).unwrap_or_else(|_| search_path.to_owned())
}

#[derive(Debug, PartialEq, Eq)]
struct Rewrite {
    url: String,
    uses: Uses,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Uses {
    Pushes,
    All,
}

impl Uses {
    fn variable(self) -> &'static str {
        match self {
            Self::Pushes => "pushInsteadOf",
            Self::All => "insteadOf",
        }
    }
}

/// A remote's URL is rewritten for pushes only, both whole and by its host, so a push to
/// another repository there, such as a remote added later, reaches the
/// helper too. An explicit push URL ignores push rewrites, so it is
/// rewritten for every use, which Git applies to every URL that starts with
/// it. That fails for a fetch URL: the helper only pushes, so the agent does
/// not start.
fn rewrites_of(urls: &super::RemoteUrls) -> Result<Vec<Rewrite>> {
    for url in &urls.push {
        if let Some(fetch) = urls
            .fetch
            .iter()
            .find(|fetch| fetch.starts_with(url.as_str()))
        {
            anyhow::bail!(
                "the push URL {url} would also rewrite fetches from {fetch}, so Shoal cannot gate pushes to it; change or remove that pushurl, or give the agent a push permission of \"direct\""
            );
        }
    }
    let hosts: Vec<String> = urls
        .fetch
        .iter()
        .flat_map(|url| host_prefixes(url))
        .collect();
    let mut gated: Vec<String> = Vec::new();
    let competing = competing_prefixes(&urls.push_rewrites, &hosts);
    for prefix in urls.fetch.iter().chain(&hosts).chain(competing) {
        if !gated.contains(prefix) {
            gated.push(prefix.clone());
        }
    }
    let fetched = (gated.into_iter()).map(|url| Rewrite {
        url,
        uses: Uses::Pushes,
    });
    let pushed = urls.push.iter().map(|url| Rewrite {
        url: url.clone(),
        uses: Uses::All,
    });
    Ok(fetched.chain(pushed).collect())
}

/// Git takes the longest prefix a URL starts with, and the first
/// configured of equally long ones, which the gate's are. Restated, they
/// thus send every URL that starts with them to the helper unchanged. The
/// configured rewrite then applies once, when the helper pushes without the
/// gate.
fn competing_prefixes<'a>(
    rewrites: &'a [(String, String)],
    hosts: &'a [String],
) -> impl Iterator<Item = &'a String> {
    (rewrites.iter())
        .filter(|(base, prefix)| {
            !base.starts_with(TRANSPORT)
                && hosts.iter().any(|host| prefix.starts_with(host.as_str()))
        })
        .map(|(_, prefix)| prefix)
}

/// The config file that sends each URL `rewrites` name to it behind
/// `prefix`, then includes `ungated`.
fn render((rewrites, prefix): (&[Rewrite], &str), ungated: Option<&Path>) -> Result<String> {
    let mut text = String::new();
    for rewrite in rewrites {
        let base = subsection(&format!("{prefix}{}", rewrite.url))?;
        let variable = rewrite.uses.variable();
        let value = quoted(&rewrite.url);
        text.push_str(&format!("[url \"{base}\"]\n\t{variable} = {value}\n"));
    }
    if let Some(ungated) = ungated {
        let path =
            (ungated.to_str()).with_context(|| format!("{} is not UTF-8", ungated.display()))?;
        text.push_str(&format!("[include]\n\tpath = {}\n", quoted(path)));
    }
    Ok(text)
}

fn subsection(name: &str) -> Result<String> {
    anyhow::ensure!(
        !name.contains('\n'),
        "a Git config section cannot name {name:?}"
    );
    Ok(name.replace('\\', "\\\\").replace('"', "\\\""))
}

fn quoted(value: &str) -> String {
    let escaped = (value.replace('\\', "\\\\").replace('"', "\\\"")).replace('\n', "\\n");
    format!("\"{escaped}\"")
}

fn host_prefixes(url: &str) -> Vec<String> {
    let (own, authority) = match url.split_once("://") {
        Some(("file", _)) => return vec![url.to_owned()],
        Some((scheme, rest)) => {
            let authority = rest.split('/').next().unwrap_or_default();
            (format!("{scheme}://{authority}/"), authority)
        }
        None => match url.split_once(':') {
            Some((authority, _)) if !authority.contains('/') => {
                (format!("{authority}:"), authority)
            }
            _ => return vec![url.to_owned()],
        },
    };
    let host = authority.rsplit('@').next().unwrap_or_default();
    let name = match host.strip_prefix('[') {
        Some(_) => host.split_inclusive(']').next().unwrap_or(host),
        None => host.split(':').next().unwrap_or(host),
    };
    if name.is_empty() {
        return vec![url.to_owned()];
    }
    vec![
        own,
        format!("https://{name}/"),
        format!("ssh://git@{name}/"),
        format!("git@{name}:"),
    ]
}

pub fn strip(command: &mut Command, env: &Environment) {
    let changes = ungating(
        |name| super::config_env::set(command, name),
        |name| env.var_os(name).map(ToOwned::to_owned),
    );
    for (name, value) in changes {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
}

/// `ls-remote` applies fetch rewrites only. A push applies a matching push
/// rewrite instead, and no fetch rewrite after it, so the listing does too.
pub async fn list_remote(url: &str, env: &Environment) -> Result<String> {
    let config = output(&["config", "--null", "--list"], env).await?;
    let rewrites = super::RemoteUrls::listed(&config).push_rewrites;
    let listing = match push_destination(&rewrites, url) {
        Some(destination) => listing_unrewritten(&destination, env),
        None => git(&["ls-remote", "--", url], env),
    };
    (super::bounded(listing).output().await).context("list the remote's refs")
}

fn listing_unrewritten(url: &str, env: &Environment) -> Command {
    let mut listing = git(&["ls-remote", "--", url], env);
    let rewrite = format!("url.{url}.insteadOf");
    super::config_env::add(&mut listing, (&rewrite, url), env);
    listing
}

/// Of equally long prefixes, the base Git meets first wins, since Git
/// gathers each base's prefixes at the place it first appears.
pub(crate) fn push_destination(rewrites: &[(String, String)], url: &str) -> Option<String> {
    let mut bases: Vec<&str> = Vec::new();
    for (base, _) in rewrites {
        if !bases.contains(&base.as_str()) {
            bases.push(base);
        }
    }
    let mut best: Option<(&str, &str)> = None;
    for base in bases {
        for (_, prefix) in rewrites.iter().filter(|(known, _)| known == base) {
            let longer = best.is_none_or(|(_, known)| prefix.len() > known.len());
            if url.starts_with(prefix.as_str()) && longer {
                best = Some((base, prefix));
            }
        }
    }
    best.map(|(base, prefix)| format!("{base}{}", &url[prefix.len()..]))
}

pub async fn resolve(rev: &str, env: &Environment) -> Result<CommitId> {
    let object = output(&["rev-parse", "--verify", "--end-of-options", rev], env)
        .await
        .with_context(|| format!("resolve {rev}"))?;
    Ok(object.trim().into())
}

pub async fn source_branch(source: &str, env: &Environment) -> Option<shoal_refs::BranchName> {
    let reference = match source {
        "HEAD" => output(&["symbolic-ref", "--quiet", "HEAD"], env)
            .await
            .ok()?,
        source => source.to_owned(),
    };
    super::strip_local(reference.trim()).map(Into::into)
}

pub async fn push_urls(remote: &str, env: &Environment) -> Result<Vec<String>> {
    let urls = output(&["remote", "get-url", "--push", "--all", remote], env).await?;
    Ok(urls.lines().map(str::to_owned).collect())
}

pub async fn porcelain_push(
    url: &str,
    (refspecs, leases): (&[String], &[(&str, &str)]),
    env: &Environment,
) -> io::Result<String> {
    let child = git(&super::porcelain_push_args(url, refspecs, leases, &[]), env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    if let Some(pid) = child.id() {
        super::move_to_last_score(pid);
    }
    let output = child.wait_with_output().await?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

async fn output(args: &[&str], env: &Environment) -> Result<String> {
    super::bounded(git(args, env)).output().await
}

fn git(args: &[impl AsRef<OsStr>], env: &Environment) -> Command {
    let mut command = Command::new(super::PROGRAM);
    crate::env::without_own(command.as_std_mut());
    command.args(args);
    strip(&mut command, env);
    command
}

#[cfg(test)]
mod tests;
