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

use anyhow::{Context, Result};
use shoal_protocol::env::UNGATED_GIT_CONFIG_SYSTEM;
use shoal_refs::CommitId;
use tokio::process::Command;

/// The transport the rewritten URLs name: Git runs `git-remote-shoal` for
/// a URL that starts with it.
const TRANSPORT: &str = "shoal::";

/// The section of the settings that rewrite URLs to [`TRANSPORT`], which
/// agents launched before the system config file pass on as settings.
const PREFIX: &str = "url.shoal::";

/// The system Git config file that sends an agent's pushes through the
/// helper: the rewrites, then an include of the file Git reads without
/// them. Git reads the system file first, and of equally long prefixes
/// takes the first configured, so the rewrites win every tie with the
/// user's own.
#[derive(Debug)]
pub struct SystemConfig {
    rewrites: Vec<Rewrite>,
}

impl SystemConfig {
    /// The file for the remotes of the repository at `worktree`; none
    /// where it has no remotes.
    pub async fn of(worktree: &Path) -> Result<Option<Self>> {
        let rewrites = rewrites_of(&super::remote_urls(worktree).await?)?;
        Ok((!rewrites.is_empty()).then_some(Self { rewrites }))
    }

    /// Write the file to `path` and have `command`'s Git read it as its
    /// system config. It includes the file that `command`'s Git reads with
    /// the environment it has at this point, which [`strip`] restores.
    pub fn apply(&self, command: &mut Command, path: &Path) -> Result<()> {
        let search_path = super::config_env::variable(command, "PATH").unwrap_or_default();
        let ungated = ungated_system_config_of(
            |name| super::config_env::set(command, name),
            |name| std::env::var_os(name),
            &command_directory(command)?,
            || super::reader::system_config_of_git_on(&search_path),
        )?;
        let contents = render(&self.rewrites, ungated.as_deref())?;
        std::fs::write(path, contents)
            .with_context(|| format!("write the push gate's {}", path.display()))?;
        let ungated = ungated.as_deref().map(Path::as_os_str);
        command
            .env("GIT_CONFIG_SYSTEM", path)
            .env(UNGATED_GIT_CONFIG_SYSTEM, ungated.unwrap_or_default())
            .env_remove("GIT_CONFIG_NOSYSTEM");
        Ok(())
    }
}

/// The directory `command` runs in, which a relative `GIT_CONFIG_SYSTEM`
/// starts from.
fn command_directory(command: &Command) -> io::Result<PathBuf> {
    match command.as_std().get_current_dir() {
        Some(directory) => std::path::absolute(directory),
        None => std::env::current_dir(),
    }
}

/// A rewrite of the URLs that start with `url` to the same URLs through
/// [`TRANSPORT`].
#[derive(Debug, PartialEq, Eq)]
struct Rewrite {
    url: String,
    uses: Uses,
}

/// The uses of a URL a [`Rewrite`] applies to.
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

/// Rewrites that send pushes to `urls` through the helper. A remote's URL
/// is rewritten for pushes only, both whole and by its host, so a push to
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

/// The prefixes of the configured push rewrites for URLs on one of
/// `hosts`. Git takes the longest prefix a URL starts with, and the first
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

/// The system config file Git reads in `directory` with the variables a
/// command sets, which `set` gives, over those it inherits, which
/// `inherited` gives: none under `GIT_CONFIG_NOSYSTEM` or an empty
/// `GIT_CONFIG_SYSTEM`, the one `GIT_CONFIG_SYSTEM` names, else Git's own,
/// which `own` gives. An inherited gate gives way to the file it includes,
/// so that the command's variables replace that file as they would
/// replace the one a Git without the gate reads.
fn ungated_system_config_of(
    set: impl Fn(&str) -> Option<Option<OsString>>,
    inherited: impl Fn(&str) -> Option<OsString>,
    directory: &Path,
    own: impl FnOnce() -> Option<PathBuf>,
) -> Result<Option<PathBuf>> {
    let inherited_gate = inherited(UNGATED_GIT_CONFIG_SYSTEM).map(|file| ungated_variables(&file));
    let variable = |name: &str| match (set(name), &inherited_gate) {
        (Some(value), _) => value,
        (None, Some(ungated)) => (ungated.iter())
            .find(|(variable, _)| *variable == name)
            .map_or_else(|| inherited(name), |(_, value)| value.clone()),
        (None, None) => inherited(name),
    };
    if super::reader::disables_system_config(variable("GIT_CONFIG_NOSYSTEM")) {
        return Ok(None);
    }
    if let Some(named) = variable("GIT_CONFIG_SYSTEM") {
        return Ok((!named.is_empty()).then(|| directory.join(named)));
    }
    let own = own().context("Git names no system config file")?;
    Ok(Some(own))
}

/// The values of the variables that choose Git's system config file once a
/// gate that includes `ungated`, empty for none, gives way to it.
fn ungated_variables(ungated: &OsStr) -> [(&'static str, Option<OsString>); 2] {
    let no_system = ungated.is_empty();
    [
        (
            "GIT_CONFIG_SYSTEM",
            (!no_system).then(|| ungated.to_owned()),
        ),
        ("GIT_CONFIG_NOSYSTEM", no_system.then(|| "1".into())),
    ]
}

/// The text of a Git config file that sets `rewrites`, then includes
/// `ungated`.
fn render(rewrites: &[Rewrite], ungated: Option<&Path>) -> Result<String> {
    let mut text = String::new();
    for rewrite in rewrites {
        let base = subsection(&format!("{TRANSPORT}{}", rewrite.url))?;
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

/// `name` as the quoted subsection of a Git config section header, which
/// holds no newline.
fn subsection(name: &str) -> Result<String> {
    anyhow::ensure!(
        !name.contains('\n'),
        "a Git config section cannot name {name:?}"
    );
    Ok(name.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `value` as a quoted Git config value.
fn quoted(value: &str) -> String {
    let escaped = (value.replace('\\', "\\\\").replace('"', "\\\"")).replace('\n', "\\n");
    format!("\"{escaped}\"")
}

/// What the URL of every repository on the host of `url` starts with: its
/// own scheme and authority, or its `user@host:`, and the host's HTTPS and
/// SSH forms that forges serve, which may repeat it. A URL that names no
/// host, such as a path, stands for itself alone.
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

/// Remove the gate from what `command` passes its Git, for a push Shoal
/// already authorized or the helper runs itself: the system config file
/// gives way to the one it includes.
pub fn strip(command: &mut Command) {
    // Agents launched before the system config file pass the rewrites on as
    // settings, and run the helper of the Shoal installed now (#4303).
    super::config_env::retain(command, |(key, _)| !is_rewrite(key));
    restore_ungated_system_config(command);
}

/// Have `command`'s Git read the system config file the gate it inherits
/// includes, in place of the gate's.
fn restore_ungated_system_config(command: &mut Command) {
    let Some(ungated) = super::config_env::variable(command, UNGATED_GIT_CONFIG_SYSTEM) else {
        return;
    };
    command.env_remove(UNGATED_GIT_CONFIG_SYSTEM);
    for (name, value) in ungated_variables(&ungated) {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
}

/// Whether the Git setting `key` is one of the rewrites; Git compares the
/// section and variable names without case.
fn is_rewrite(key: &OsStr) -> bool {
    let key = key.to_string_lossy();
    let Some(rest) = key
        .get(..PREFIX.len())
        .filter(|start| start.eq_ignore_ascii_case(PREFIX))
        .map(|_| &key[PREFIX.len()..])
    else {
        return false;
    };
    let variable = rest.rsplit_once('.').map(|(_, variable)| variable);
    variable.is_some_and(|variable| {
        variable.eq_ignore_ascii_case("pushInsteadOf") || variable.eq_ignore_ascii_case("insteadOf")
    })
}

/// The refs where a push to `url` goes, as `git ls-remote` prints them.
/// `ls-remote` applies fetch rewrites only. A push applies a matching push
/// rewrite instead, and no fetch rewrite after it, so the listing does too.
pub async fn list_remote(url: &str) -> Result<String> {
    let config = output(&["config", "--null", "--list"]).await?;
    let rewrites = super::RemoteUrls::listed(&config).push_rewrites;
    let listing = match push_destination(&rewrites, url) {
        Some(destination) => listing_unrewritten(&destination),
        None => git(&["ls-remote", "--", url]),
    };
    (super::bounded(listing).output().await).context("list the remote's refs")
}

/// `ls-remote` at `url` past the fetch rewrites: a rule that maps all of
/// `url` to itself is longer than any other prefix it starts with.
fn listing_unrewritten(url: &str) -> Command {
    let mut listing = git(&["ls-remote", "--", url]);
    super::config_env::add(&mut listing, &format!("url.{url}.insteadOf"), url);
    listing
}

/// `url` as the push rewrites `rewrites`, `(base, prefix)` in configuration
/// order, rewrite it: by the longest prefix it starts with, and of equally
/// long ones by the base Git meets first, since Git gathers each base's
/// prefixes at the place it first appears. `None` when no prefix matches.
fn push_destination(rewrites: &[(String, String)], url: &str) -> Option<String> {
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

/// The object `rev` names.
pub async fn resolve(rev: &str) -> Result<CommitId> {
    let object = output(&["rev-parse", "--verify", "--end-of-options", rev])
        .await
        .with_context(|| format!("resolve {rev}"))?;
    Ok(object.trim().into())
}

/// Every push URL of `remote`.
pub async fn push_urls(remote: &str) -> Result<Vec<String>> {
    let urls = output(&["remote", "get-url", "--push", "--all", remote]).await?;
    Ok(urls.lines().map(str::to_owned).collect())
}

/// Push `refspecs` to `url` without the hooks Git already ran, and return
/// what `git push --porcelain` printed. `leases` pairs each destination ref
/// with the object `--force-with-lease` expects there. Git's progress and
/// errors reach the user on this process's stderr, and a push has no time
/// limit, since its time grows with what it sends.
pub async fn porcelain_push(
    url: &str,
    refspecs: &[String],
    leases: &[(&str, &str)],
) -> io::Result<String> {
    let output = git(&super::porcelain_push_args(url, refspecs, leases))
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .await?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

async fn output(args: &[&str]) -> Result<String> {
    super::bounded(git(args)).output().await
}

/// Git in the repository Git runs the helper for, which the variables it
/// exports name, without the rewrites.
fn git(args: &[impl AsRef<OsStr>]) -> Command {
    let mut command = Command::new(super::PROGRAM);
    command.args(args);
    strip(&mut command);
    command
}

#[cfg(test)]
mod tests;
